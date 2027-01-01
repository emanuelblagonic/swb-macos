"""Ends the programs that a tool started (Chromium above all) when the tool ends, however it
ends.

Playwright closes Chromium when a command ends in order. When the command is killed (the
timeout of a `subprocess.run` around `uv run` kills only `uv`), or when a page hangs the
renderer, Chromium stayed and grew without end: on 2026-12-31 the leftovers of a script took
all the memory of the machine. So `guard()` starts a watcher, a small process of its own that
runs this file. It ends everything that the tool started as soon as

- the tool's process is gone (the pipe between the two closes), or
- `uv`, which started the tool, is gone; the watcher then ends the tool too.

Chromium overwrites its environment, and its processes lose their parents when the first one
is killed. Only their session stays: Playwright starts each Chromium in a session of its own.
The watcher therefore remembers the processes below the tool while they run, and ends them
and every process of the sessions that they lead. This file uses only the standard library,
and nothing of `swbtools`: the watcher runs it alone.
"""

import os
import select
import signal
import subprocess
import sys
import threading
import time
from collections.abc import Iterator
from contextlib import suppress
from pathlib import Path
from typing import NamedTuple

POLL_S = 0.25
"""How often the watcher looks for new processes."""

END_S = 10.0
"""How long `Processes.end` tries. A killed process ends at once unless the kernel holds it."""


class Stat(NamedTuple):
    """The fields of `/proc/PID/stat` that identify a process and its place."""

    state: str
    parent: int
    session: int
    start: int
    """The start time in ticks: with the PID it names one process for ever."""


def read_stat(pid: int) -> Stat | None:
    """`None` when there is no such process."""
    try:
        text = Path(f"/proc/{pid}/stat").read_text(encoding="utf-8", errors="replace")
    except OSError:
        return None
    fields = text[text.rindex(")") + 2 :].split()
    return Stat(fields[0], int(fields[1]), int(fields[3]), int(fields[19]))


def _children(pid: int) -> Iterator[int]:
    for file in Path(f"/proc/{pid}/task").glob("*/children"):
        with suppress(OSError):
            yield from map(int, file.read_text(encoding="ascii").split())


def _kill(pid: int, start: int) -> None:
    """Kills the process with this PID and start time, and no other one that got the PID.
    (Between the check and the signal the PID cannot come round again: the kernel gives the
    numbers in turn. The Python of `uv` has no `os.pidfd_open`, which would exclude it.)"""
    stat = read_stat(pid)
    if stat is not None and stat.start == start:
        with suppress(OSError):
            os.kill(pid, signal.SIGKILL)


class Processes:
    """The processes that were started below the process `root`, also those whose parents
    ended since. `skip` is a process that does not count (the watcher)."""

    def __init__(self, root: int, skip: int) -> None:
        self._root = root
        self._skip = skip
        self._seen: dict[int, int] = {}
        self._sessions: dict[int, int] = {}

    def update(self) -> None:
        """Looks for new processes below the root and below every process seen before."""
        self._seen = {pid: start for pid, start in self._seen.items() if self._is(pid, start)}
        queue = [self._root, *self._seen]
        done = {self._skip}
        while queue:
            pid = queue.pop()
            if pid in done:
                continue
            done.add(pid)
            queue.extend(_children(pid))
            stat = read_stat(pid)
            if pid == self._root or stat is None:
                continue
            self._seen[pid] = stat.start
            if stat.session == pid:
                self._sessions[pid] = stat.start

    @staticmethod
    def _is(pid: int, start: int) -> bool:
        stat = read_stat(pid)
        return stat is not None and stat.start == start

    def _in_sessions(self) -> dict[int, int]:
        """The live processes of the sessions. The kernel does not give the number of a
        session to a new process while the session has members, so a leader with another
        start time means that the old session is gone."""
        for leader, start in list(self._sessions.items()):
            stat = read_stat(leader)
            if stat is not None and stat.start != start:
                del self._sessions[leader]
        found = {}
        for entry in Path("/proc").iterdir():
            if entry.name.isdigit() and self._sessions:
                stat = read_stat(int(entry.name))
                if stat is not None and stat.session in self._sessions and stat.state != "Z":
                    found[int(entry.name)] = stat.start
        return found

    def end(self, only_sessions: bool = False) -> bool:
        """Kills the processes until none is left; false when some stay for `END_S`. With
        `only_sessions`, only those in sessions of their own (every Chromium, not
        Playwright's driver)."""
        deadline = time.monotonic() + END_S
        while True:
            self.update()
            left = self._in_sessions()
            if not only_sessions:
                for pid, start in self._seen.items():
                    stat = read_stat(pid)
                    if stat is not None and stat.state != "Z":
                        left[pid] = start
            if not left:
                return True
            if time.monotonic() > deadline:
                return False
            for pid, start in left.items():
                _kill(pid, start)
            time.sleep(0.02)


_watcher: subprocess.Popen[bytes] | None = None
_guard_lock = threading.Lock()


def guard() -> None:
    """Starts the watcher of this process, once. Every launch of Chromium or swb calls it
    first."""
    # Threads can call it at the same time. The pipe of a second watcher would close at once,
    # and that watcher would end the programs of a tool that still runs.
    with _guard_lock:
        if _watcher is None and Path("/proc/self/stat").exists():
            _start_watcher()


def _start_watcher() -> None:
    global _watcher
    parent = os.getppid()
    with suppress(OSError):
        if Path(f"/proc/{parent}/comm").read_text(encoding="utf-8").strip() != "uv":
            parent = 0
    # A session of its own: a signal to the group of the tool does not reach the watcher.
    # The tool holds the pipe until it ends, and its children do not inherit it.
    _watcher = subprocess.Popen(
        [sys.executable, "-I", "-S", __file__, str(os.getpid()), str(parent)],
        stdin=subprocess.PIPE,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        start_new_session=True,
        env={},
        cwd="/",
    )


def end_chromium() -> bool:
    """Kills every Chromium that this process started (a page hangs it) and leaves the
    others. False when one stays."""
    skip = _watcher.pid if _watcher is not None else 0
    return Processes(os.getpid(), skip).end(only_sessions=True)


def watch(tool: int, parent: int) -> None:
    """The watcher: waits for the end of the process `tool`, or of `parent` (`uv`; 0: none),
    then ends everything that `tool` started."""
    for number in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        signal.signal(number, signal.SIG_IGN)
    started = read_stat(tool)
    processes = Processes(tool, os.getpid())
    while started is not None:
        processes.update()
        if select.select([0], [], [], POLL_S)[0] and not os.read(0, 1):
            break
        stat = read_stat(tool)
        if stat is None or stat.start != started.start:
            break
        if parent and stat.parent != parent:
            _kill(tool, started.start)
            break
    processes.end()


if __name__ == "__main__":
    watch(int(sys.argv[1]), int(sys.argv[2]))
