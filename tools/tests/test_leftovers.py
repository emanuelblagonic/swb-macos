"""Tests of `swbtools.leftovers`: nothing that a tool started outlives it."""

import json
import os
import signal
import subprocess
import sys
import time
from pathlib import Path

import pytest

from swbtools import leftovers, probe
from swbtools.leftovers import Processes, read_stat

TOOLS = Path(__file__).parents[1]

TOOL = """
import subprocess, sys, time
from swbtools import leftovers
leftovers.guard()
# As Playwright starts Chromium: a program in a session of its own, with children. The
# parent of the last child ends first.
shell = "sleep 300 & (sleep 300 & echo $!) ; echo $$; wait"
child = subprocess.Popen(["sh", "-c", shell], stdout=subprocess.PIPE, text=True,
                         start_new_session=True)
print(child.stdout.readline().strip(), child.stdout.readline().strip(), flush=True)
time.sleep(float(sys.argv[1]))
"""


def wait_until(condition, limit_s=10):
    end = time.monotonic() + limit_s
    while not condition():
        assert time.monotonic() < end, "the condition did not come true"
        time.sleep(0.02)


def session_members(session: int) -> list[int]:
    stats = {int(p.name): read_stat(int(p.name)) for p in Path("/proc").glob("[0-9]*")}
    return [pid for pid, s in stats.items() if s and s.session == session and s.state != "Z"]


@pytest.fixture
def start_tool():
    """Starts the tool; gives it and the session of its child. Nothing stays when a test fails."""
    tools, sessions = [], []

    def start(*command: str, run_s: float = 300) -> tuple[subprocess.Popen, int]:
        tool = subprocess.Popen(
            [*command, "-c", TOOL, str(run_s)], stdout=subprocess.PIPE, text=True, cwd=TOOLS
        )
        tools.append(tool)
        assert tool.stdout is not None
        _, session = map(int, tool.stdout.readline().split())
        sessions.append(session)
        assert len(session_members(session)) == 3
        return tool, session

    yield start
    for pid in [pid for session in sessions for pid in session_members(session)]:
        os.kill(pid, signal.SIGKILL)
    for tool in tools:
        tool.kill()
        tool.communicate()


@pytest.mark.parametrize("number", [signal.SIGKILL, signal.SIGTERM, signal.SIGINT])
def test_a_killed_tool_leaves_nothing(start_tool, number):
    tool, session = start_tool(sys.executable)
    time.sleep(2 * leftovers.POLL_S)
    tool.send_signal(number)
    tool.wait()
    wait_until(lambda: not session_members(session))


def test_a_tool_that_ends_leaves_nothing(start_tool):
    tool, session = start_tool(sys.executable, run_s=0.6)
    assert tool.wait() == 0
    wait_until(lambda: not session_members(session))


def test_killing_uv_ends_the_tool_and_its_programs(start_tool):
    """What `subprocess.run(["uv", "run", ...], timeout=...)` does."""
    tool, session = start_tool("uv", "run", "python")
    python = read_stat(session).parent
    time.sleep(2 * leftovers.POLL_S)
    tool.kill()
    tool.wait()
    wait_until(lambda: not session_members(session) and read_stat(python) is None)


def test_other_processes_stay(start_tool):
    other = subprocess.Popen(["sleep", "300"], start_new_session=True)
    try:
        tool, session = start_tool(sys.executable)
        time.sleep(2 * leftovers.POLL_S)
        tool.kill()
        tool.wait()
        wait_until(lambda: not session_members(session))
        assert other.poll() is None
    finally:
        other.kill()
        other.wait()


def test_only_sessions_leaves_the_plain_children():
    plain = subprocess.Popen(["sleep", "300"])
    leader = subprocess.Popen(["sleep", "300"], start_new_session=True)
    try:
        skip = leftovers._watcher.pid if leftovers._watcher is not None else 0
        assert Processes(os.getpid(), skip).end(only_sessions=True)
        assert leader.wait() == -signal.SIGKILL
        assert plain.poll() is None
    finally:
        plain.kill()
        plain.wait()


def test_a_page_that_hangs_ends_chromium(chromium, tmp_path, monkeypatch, caplog):
    """The load does not end: the probe kills Chromium, names the case and returns."""
    html = "<script>for(;;);</script>"
    case = {"name": "spins", "html": html, "javascript": True, "measure": [{"boxes": "body"}]}
    file = tmp_path / "case.json"
    file.write_text(json.dumps({"cases": [case]}))
    monkeypatch.setattr(probe, "LOAD_LIMIT_S", 1.5)
    assert probe.probe([file], [], None, 1.0, True) == 2
    assert "case 'spins' hangs Chromium: the load did not finish" in caplog.text
    skip = leftovers._watcher.pid
    processes = Processes(os.getpid(), skip)
    processes.update()
    assert not processes._in_sessions()
