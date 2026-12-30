"""`just job` and `just wait` (tools/swbtools/jobs.py) and the hook against `sleep`."""

import importlib.util
import json
import subprocess
import sys
import time
from pathlib import Path

import pytest

from swbtools import jobs, paths

HOOK = paths.repo_root() / "tools" / "hooks" / "no_sleep.py"


@pytest.fixture
def board(tmp_path) -> jobs.Jobs:
    return jobs.Jobs(tmp_path / "jobs", [])


def test_a_call_returns_the_exit_code_at_the_end_of_the_job(board, capsys):
    board.start("lint", ["bash", "-c", "echo out; echo 'error: broken' >&2; exit 3"])
    start = time.monotonic()
    assert board.wait("lint", 30) == 3
    assert time.monotonic() - start < 5
    text = capsys.readouterr().out
    assert "lint: exit 3 after" in text and "out" in text and "error: broken" in text


def test_a_job_that_still_runs_gives_its_own_code_and_ends_later(board, capsys):
    board.start("slow", ["sleep 1; echo done"])
    assert board.wait("slow", 0.2) == jobs.RUNNING
    assert "RUNNING: slow" in capsys.readouterr().out
    with pytest.raises(jobs.JobError, match="still runs"):
        board.start("slow", ["true"])
    assert board.wait("slow", 30) == 0
    assert "done" in capsys.readouterr().out


def test_another_process_can_wait_for_the_job(board):
    board.start("a", ["sleep 0.5; exit 4"])
    code = (
        "import sys; from pathlib import Path; from swbtools.jobs import Jobs;"
        "sys.exit(Jobs(Path(sys.argv[1]), []).wait('a', 30))"
    )
    done = subprocess.run([sys.executable, "-c", code, str(board.directory)], cwd=HOOK.parents[1])
    assert done.returncode == 4


def test_a_stopped_job_has_ended_without_a_code(board, capsys):
    board.start("long", ["sleep 60"])
    board.stop("long")
    assert board.wait("long", 5) == jobs.LOST
    assert "killed" in capsys.readouterr().out
    with pytest.raises(jobs.JobError, match="has ended"):
        board.stop("long")


@pytest.mark.parametrize("name", ["", "../x", "a/b", ".hidden", "a b"])
def test_a_job_name_is_a_plain_file_name(board, name):
    with pytest.raises(jobs.JobError, match="bad job name"):
        board.start(name, ["true"])


def test_an_unknown_job_is_an_error(board):
    with pytest.raises(jobs.JobError, match="no job"):
        board.wait("nothing", 1)


def test_the_summary_names_the_failures_before_the_end_of_the_log(tmp_path):
    log = tmp_path / "x.log"
    lines = ["test a::b ... FAILED", "test a::c ... ok", "thread 'x' panicked at src/a.rs:1:2:"]
    lines += ["FAILED tests/test_x.py::test_y", "error[E0308]: mismatched types"]
    log.write_text("\n".join([*lines, *(f"line {n}" for n in range(30))]))
    failures, tail = jobs.summary(log)
    assert failures == [lines[0], *lines[2:]]
    assert tail[-1] == "line 29" and len(tail) == jobs.TAIL_LINES
    log.write_text("\n".join(["error: x"] * 50 + ["end"] * jobs.TAIL_LINES))
    failures, _ = jobs.summary(log)
    assert len(failures) == jobs.MAX_FAILURES + 1 and failures[-1] == "... and 30 more"


# --- The hook ------------------------------------------------------------------


def hook_module():
    spec = importlib.util.spec_from_file_location("no_sleep", HOOK)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@pytest.mark.parametrize(
    "command",
    [
        "sleep 100",
        "sleep 100; tail -n 5 x.log",
        "tail x && sleep 60",
        "while true; do sleep 30; done",
        "(sleep 2m)",
        "until grep -q done x\ndo\n  sleep 10\ndone",
        "sleep infinity",
        "sleep 3 3",
        "time sleep 6.5",
        "X=1 sleep 60",
        "timeout 90 sleep 60",
        "timeout -k 5 90s sleep 60",
        "bash -c 'sleep 60'",
        'timeout 100 bash -lc "make; sleep 60"',
        "cat >x <<'E'\nsleep 1\nE\nsleep 60",
    ],
)
def test_the_hook_refuses_a_long_sleep(command):
    assert hook_module().refused(command)


@pytest.mark.parametrize(
    "command",
    [
        "sleep 1",
        "sleep 5",
        "sleep 0.5; echo x",
        "until curl -s localhost; do sleep 1; done",
        "echo 'sleep 100'",
        "rg 'sleep 100' docs",
        "git commit -m 'Agents sleep 100 s'",
        'git commit -m "a; sleep 10"',
        "timeout 100 bash -c 'until test -e x; do sleep 1; done'",
        "just wait tests",
        "sleep $DELAY",
        "cat >x.sh <<'E'\nsleep 100\nE\nls",
        'python3 - <<"END"\nsleep 100\nEND',
    ],
)
def test_the_hook_lets_other_commands_pass(command):
    assert not hook_module().refused(command)


def run_hook(text: str) -> subprocess.CompletedProcess:
    return subprocess.run([sys.executable, HOOK], input=text, capture_output=True, text=True)


def test_the_hook_speaks_the_protocol_of_claude_code():
    refused = run_hook(json.dumps({"tool_name": "Bash", "tool_input": {"command": "sleep 90"}}))
    assert refused.returncode == 2 and "just wait NAME" in refused.stderr
    passed = run_hook(json.dumps({"tool_name": "Bash", "tool_input": {"command": "ls"}}))
    assert (passed.returncode, passed.stderr) == (0, "")
    assert run_hook("not json").returncode == 0


def test_the_settings_of_claude_code_name_the_hook():
    settings = json.loads((paths.repo_root() / ".claude" / "settings.json").read_text())
    commands = [h["command"] for m in settings["hooks"]["PreToolUse"] for h in m["hooks"]]
    assert any(Path(c.split()[-1]).name == HOOK.name for c in commands)
