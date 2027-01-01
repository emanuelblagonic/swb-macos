"""What the GUI tools of the pointer lock share (`swbtools gui-pointer-lock`,
`swbtools gui-voxel`): the result type with its checks and its report, the
log reader and the counting of its lines, XTEST pointer helpers, and the
session that starts a private `Xvfb` and swb's GUI on it and stops both,
also after an error.
"""

import json
import logging
import subprocess
import threading
import time
from collections.abc import Iterator, Mapping, Sequence
from contextlib import contextmanager
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from swbtools import automation, leftovers
from swbtools.gui_latency import gui_environment, start_xvfb, stop
from swbtools.xinput import XDisplay

log = logging.getLogger(__name__)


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


def count_log(result: Result, text: str) -> int:
    """The number of lines of the GUI's log that contain `text`."""
    return sum(text in line for line in result.log_lines)


def collect(stream: Any, lines: list[str]) -> threading.Thread:
    """Reads `stream` line by line into `lines` in a daemon thread (the GUI's stderr)."""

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


def click_at(display: XDisplay, x: int, y: int) -> None:
    """A click of the first button at a point of the window (in window pixels)."""
    display.motion(x, y)
    time.sleep(0.2)
    display.button(1, True)
    display.button(1, False)


@contextmanager
def gui_session(
    binary: Path,
    arguments: Sequence[str],
    result: Result,
    window_size: tuple[int, int],
    extra_environment: Mapping[str, str | None] | None = None,
) -> Iterator[tuple[XDisplay, int, str]]:
    """Starts a private `Xvfb` and the GUI `binary` with `arguments` (after
    `--remote-port 0`) on it, and gives the display, the window (set to
    `window_size`) and the automation server's address. The GUI's stderr goes to
    `result.log_lines`. A value of `None` in `extra_environment` removes the
    variable. Leaving the block stops the GUI and the X server by their
    PIDs, also after an error."""
    leftovers.guard()
    xvfb, name = start_xvfb()
    gui: subprocess.Popen[str] | None = None
    display: XDisplay | None = None
    reader: threading.Thread | None = None
    try:
        display = XDisplay(name)
        environment = gui_environment(name, "swb::gui::lock=debug")
        for key, value in (extra_environment or {}).items():
            if value is None:
                environment.pop(key, None)
            else:
                environment[key] = value
        gui = subprocess.Popen(
            [str(binary), "--remote-port", "0", *arguments],
            env=environment,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        reader = collect(gui.stderr, result.log_lines)
        address = automation.read_address(gui)
        window = display.wait_for_window(30.0)
        display.move_resize(window, 0, 0, *window_size)
        yield display, window, address
    finally:
        if display is not None:
            display.close()
        if gui is not None:
            stop(gui)
        if reader is not None:
            reader.join(timeout=2)
        stop(xvfb)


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
