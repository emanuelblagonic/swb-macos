"""Running the swb binary.

All swb command lines are built here, so that a change of swb's flags needs
a change in this file only.
"""

import contextlib
import logging
import os
import struct
import subprocess
from collections.abc import Iterator
from pathlib import Path
from typing import IO

from swbtools import paths

log = logging.getLogger(__name__)

SWB_TIMEOUT_S = 300
"""Upper limit for one swb run (the page load timeout is swb's `--timeout`)."""

MAX_SCALE = 8.0
"""The largest `--scale` of swb (`MAX_SCALE` of the engine); a probe case's `scale` and
`compare --scale` use the same limit."""


def valid_in_range(value: object, low: float, high: float, *, low_open: bool = False) -> bool:
    """True if `value` is a number from `low` to `high` (`low` itself only if not `low_open`).
    A bool and NaN are not numbers here; infinity is out of range."""
    return (
        isinstance(value, (int, float))
        and not isinstance(value, bool)
        and (low < value if low_open else low <= value)  # NaN fails both comparisons
        and value <= high
    )


def valid_scale(scale: object) -> bool:
    """True if `scale` is a number that swb's `--scale` accepts: above 0, at most
    `MAX_SCALE` (a bool, NaN and infinity are not)."""
    return valid_in_range(scale, 0, MAX_SCALE, low_open=True)


def f32(value: float) -> float:
    """`value` rounded to a single-precision float (as Rust's `f32`)."""
    return struct.unpack("f", struct.pack("f", value))[0]


def scale_option(scale: float) -> list[str]:
    """The `--scale` option of swb for `scale`: none at scale 1 (swb's default, so that the
    command lines of scale-1 runs stay as they are)."""
    return [] if scale == 1 else ["--scale", f"{scale:g}"]


def find_swb(explicit: Path | None = None) -> Path | None:
    """Returns the swb binary: `explicit`, the `SWB` environment variable,
    `target/release/swb` or `target/debug/swb`, in that order. Returns None
    if none exists."""
    if explicit is not None:
        return explicit if explicit.is_file() else None
    from_env = os.environ.get("SWB")
    if from_env:
        return Path(from_env) if Path(from_env).is_file() else None
    target = paths.repo_root() / "target"
    for candidate in (target / "release" / "swb", target / "debug" / "swb"):
        if candidate.is_file():
            return candidate
    return None


def record_command(swb: Path, fixture: Path, url: str) -> list[str]:
    """Command line that loads `url` from the network and records every
    response into the fixture directory (merging with its manifest)."""
    return [str(swb), "--headless", "--record", str(fixture), url]


def record_missing_command(swb: Path, fixture: Path, url: str) -> list[str]:
    """Command line that loads `url` from the fixture and fetches only the
    responses that the fixture does not have, adding them to it."""
    return [str(swb), "--headless", "--record-missing", str(fixture), url]


def size_text(value: float) -> str:
    """A viewport side for `--size` (CSS px; swb takes fractions): a whole number as it is,
    else up to 4 decimals (`1163.6364`), or the shortest text that swb's single-precision
    parse reads as the same number as `value` (`853.3334` for the `f32` 853.333374)."""
    if value == int(value):
        return str(int(value))
    text = f"{value:.4f}".rstrip("0").rstrip(".")
    digits = 5
    while f32(float(text)) != f32(value) and digits < 12:
        text = f"{value:.{digits}g}"
        digits += 1
    return text


def replay_options(
    swb: Path,
    fixture: Path,
    viewport: tuple[float, float],
    animations: bool = False,
    scale: float = 1.0,
) -> list[str]:
    """The start of a command line that serves all requests from the fixture
    and uses the test fonts and the viewport size. `compare` and `perf` use
    the same settings. Animations are off, as in Chromium's references
    (docs/testing.md, "Animations in the references"), unless `animations`
    (the exit test of videojs.org runs with them on). `viewport` is in CSS px; with `scale`
    (`compare --scale`) swb draws at that device pixel ratio (`--scale`)."""
    width, height = viewport
    return [
        str(swb),
        "--headless",
        "--replay",
        str(fixture),
        "--test-fonts",
        "--size",
        f"{size_text(width)}x{size_text(height)}",
        *scale_option(scale),
        *([] if animations else ["--animations", "off"]),
    ]


def replay_command(
    swb: Path,
    fixture: Path,
    url: str,
    viewport: tuple[float, float],
    boxes: Path,
    screenshot: Path,
    extra: list[str] | None = None,
    scale: float = 1.0,
) -> list[str]:
    """Command line that loads `url` from the fixture with the test fonts and
    writes a box dump and a first-viewport screenshot. `extra` are
    additional swb options, for example `--js`; `scale` is `--scale`."""
    return [
        *replay_options(swb, fixture, viewport, scale=scale),
        "--dump-boxes",
        str(boxes),
        "--screenshot",
        str(screenshot),
        *(extra or []),
        url,
    ]


def full_page_command(
    swb: Path,
    fixture: Path,
    url: str,
    viewport: tuple[float, float],
    screenshot: Path,
    scale: float = 1.0,
) -> list[str]:
    """Command line that loads `url` from the fixture with the test fonts and
    writes a full-page screenshot (`scale`: `--scale`)."""
    return [
        *replay_options(swb, fixture, viewport, scale=scale),
        "--full-page",
        "--screenshot",
        str(screenshot),
        url,
    ]


def probe_command(
    swb: Path,
    url: str,
    viewport: tuple[float, float],
    boxes: Path,
    screenshot: Path | None = None,
    extra: list[str] | None = None,
    animations: bool = True,
) -> list[str]:
    """Command line that loads `url` (a local file) with the test fonts and
    writes a box dump and, if `screenshot` is given, a full-page
    screenshot. `extra` are additional swb options (`--js`, `--eval EXPR`).
    Without `animations`, swb runs with `--animations off`, as Chromium
    stops the animations of a case without `"animations": true`. `probe`
    uses it."""
    width, height = viewport
    shot = ["--full-page", "--screenshot", str(screenshot)] if screenshot is not None else []
    off = [] if animations else ["--animations", "off"]
    return [
        str(swb),
        "--headless",
        "--test-fonts",
        "--size",
        f"{size_text(width)}x{size_text(height)}",
        *off,
        "--dump-boxes",
        str(boxes),
        *shot,
        *(extra or []),
        url,
    ]


def hostile_command(
    swb: Path,
    url: str,
    viewport: tuple[float, float],
    timeout_s: int,
    boxes: Path,
    screenshot: Path,
    extra: list[str] | None = None,
    scale: float = 1.0,
) -> list[str]:
    """Command line that loads a hostile page (`url`, normally `file://`)
    with the test fonts, a page load timeout of `timeout_s` and the whole
    pipeline, including the box dump and the screenshot. `extra` are
    additional swb options, for example `--full-page`. `viewport` is in CSS
    px and `scale` is `--scale` (none at 1, so that the command line of a
    run at 100 % is unchanged)."""
    width, height = viewport
    return [
        str(swb),
        "--headless",
        "--test-fonts",
        "--size",
        f"{size_text(width)}x{size_text(height)}",
        *scale_option(scale),
        "--timeout",
        str(timeout_s),
        "--dump-boxes",
        str(boxes),
        "--screenshot",
        str(screenshot),
        *(extra or []),
        url,
    ]


def serve_command(
    swb: Path,
    viewport: tuple[int, int],
    fixture: Path | None = None,
    test_fonts: bool = True,
    javascript: bool = False,
    animations: bool = True,
) -> list[str]:
    """Command line that starts a headless swb with the automation server on
    a free port (swb prints the address on its first output line). With
    `fixture`, all requests are served from it. With `javascript`, the
    session starts with JavaScript on (`--js`). With `animations` false it
    passes `--animations off` (the references of Chromium run without
    animations)."""
    width, height = viewport
    command = [str(swb), "--headless", "--remote-port", "0", "--size", f"{width}x{height}"]
    if fixture is not None:
        command += ["--replay", str(fixture)]
    if test_fonts:
        command.append("--test-fonts")
    if javascript:
        command.append("--js")
    if not animations:
        command += ["--animations", "off"]
    return command


def bench_command(
    swb: Path,
    fixture: Path,
    url: str,
    viewport: tuple[int, int],
    runs: int,
    extra: list[str] | None = None,
) -> list[str]:
    """Command line that loads `url` from the fixture with the test fonts and
    prints the time of each pipeline stage and interaction stage as JSON
    (`--bench`). `extra` are additional swb options, for example the
    JavaScript options of a JavaScript fixture."""
    return [*replay_options(swb, fixture, viewport), *(extra or []), "--bench", str(runs), url]


def run(command: list[str], log_file: Path | None = None, stdout_file: Path | None = None) -> int:
    """Runs swb and returns its exit status. stderr (swb's log) goes to
    `log_file` if given, otherwise to this process's stderr. With
    `stdout_file`, stdout goes there and only stderr goes to `log_file`."""
    log.info("running %s", " ".join(command))
    env = dict(os.environ)
    env.setdefault("RUST_LOG", "warn")
    try:
        if log_file is None:
            result = subprocess.run(command, env=env, timeout=SWB_TIMEOUT_S, check=False)
        else:
            log_file.parent.mkdir(parents=True, exist_ok=True)
            with log_file.open("wb") as output, _stdout(stdout_file, output) as out:
                result = subprocess.run(
                    command,
                    env=env,
                    stdout=out,
                    stderr=output,
                    timeout=SWB_TIMEOUT_S,
                    check=False,
                )
    except subprocess.TimeoutExpired:
        log.error("swb did not finish in %d s", SWB_TIMEOUT_S)
        return -1
    return result.returncode


@contextlib.contextmanager
def _stdout(stdout_file: Path | None, shared: IO[bytes]) -> Iterator[IO[bytes]]:
    """The stdout target of `run`: `stdout_file` if given, else `shared` (the
    log file, which also receives stderr)."""
    if stdout_file is None:
        yield shared
        return
    with stdout_file.open("wb") as handle:
        yield handle
