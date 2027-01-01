"""`just repeat` (tools/swbtools/test_repeat.py): the parts that need no cargo, and runs of
small scripts in place of test programs."""

import os
import subprocess
import time
from pathlib import Path

import pytest

from swbtools import test_repeat, test_run
from swbtools.test_repeat import Result, Series
from swbtools.test_run import Program

GOOD = "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured"
NONE = "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured"


@pytest.fixture
def program(tmp_path, monkeypatch):
    """Makes a program out of a shell script; `run-capped` only runs it."""
    (tmp_path / ".cargo").mkdir()
    monkeypatch.setattr(test_run, "ROOT", tmp_path)

    def write(path: Path, text: str) -> Path:
        path.write_text(f"#!/usr/bin/env bash\n{text}\n")
        path.chmod(0o755)
        return path

    write(tmp_path / ".cargo" / "run-capped", 'exec "$@"')

    def make(name: str, text: str, crate: str = "swb-web") -> Program:
        path = write(tmp_path / f"{crate}-{name}", text)
        return Program(crate, name, [str(path)], str(tmp_path), {"PATH": "/usr/bin:/bin"})

    return make


def test_the_passed_runs_are_counted_and_the_first_failure_has_its_message(program, tmp_path):
    # Every third run fails.
    counting = program(
        "third",
        f"""echo x >> count
        if [ $(($(wc -l < count) % 3)) = 0 ]; then
            echo "thread 't' panicked at a.rs:1:2:"; echo "run $(wc -l < count)"; exit 101
        fi
        echo '{GOOD}'""",
    )
    series = test_repeat.repeat(counting, "t", 7, 1, tmp_path, "alone")
    assert (series.runs, series.passed, series.ok) == (7, 5, False)
    assert series.message == "a.rs:1:2: run 3"
    # A name that is no test runs nothing, and does not pass.
    empty = program("empty", f"echo '{NONE}'")
    assert test_repeat.repeat(empty, "t", 2, 1, tmp_path, "alone").passed == 0


def test_a_check_runs_alone_and_under_load(program, tmp_path, monkeypatch):
    monkeypatch.setattr(test_repeat, "ALONE", 3)
    monkeypatch.setattr(test_repeat, "LOADED", 2)
    good = program("good", f"echo x >> count; echo '{GOOD}'")
    result = test_repeat.check(good, "t", 1, 1, tmp_path)
    assert result.ok and (result.alone.passed, result.loaded.passed) == (3, 2)
    assert (tmp_path / "count").read_text() == "x\n" * 5
    # A long test runs less often.
    monkeypatch.setattr(test_repeat, "LONG_S", 0.0)
    result = test_repeat.check(good, "t", 1, 1, tmp_path)
    assert (result.alone.runs, result.loaded.runs) == (5, 3)


def test_the_text_has_both_counts_and_the_failure():
    good = Result("web/x t", Series(20, 20), Series(10, 10))
    assert "ok: web/x t: 20 of 20 alone" in test_repeat.text_of(good)
    bad = Result("web/x t", Series(20, 20), Series(10, 9, "too late"))
    text = test_repeat.text_of(bad)
    assert text.startswith("FAILED") and "9 of 10 under load" in text
    assert "first failure under load: too late" in text


def is_alive(pid: int) -> bool:
    try:
        return Path(f"/proc/{pid}/stat").read_text().rpartition(")")[2].split()[0] != "Z"
    except OSError:
        return False


def children() -> list[int]:
    listing = subprocess.run(
        ["ps", "-o", "pid=,args=", "--ppid", str(os.getpid())], capture_output=True, text=True
    ).stdout
    return [int(line.split()[0]) for line in listing.splitlines() if "getppid" in line]


@pytest.mark.parametrize("error", [None, ValueError, KeyboardInterrupt])
def test_the_busy_loops_end_with_the_block(error):
    try:
        with test_repeat.busy_loops(2):
            loops = children()
            assert len(loops) == 2
            if error:
                raise error
    except (ValueError, KeyboardInterrupt):
        pass
    assert not any(is_alive(pid) for pid in loops)


def test_a_load_that_ended_early_does_not_count(monkeypatch):
    monkeypatch.setattr(test_repeat, "BUSY_LOOP", "pass")
    with pytest.raises(RuntimeError, match="ended early"), test_repeat.busy_loops(1):
        os.waitid(os.P_ALL, 0, os.WEXITED | os.WNOWAIT)


def test_a_busy_loop_ends_when_its_parent_is_gone():
    # The shell starts the loop in the background, prints its number and ends.
    shell = 'python3 -c "$1" $$ > /dev/null & echo $!'
    output = subprocess.run(
        ["bash", "-c", shell, "bash", test_repeat.BUSY_LOOP], capture_output=True, text=True
    ).stdout
    deadline = time.monotonic() + 30
    while is_alive(int(output)):
        assert time.monotonic() < deadline
        time.sleep(0.05)


def test_the_threads_of_the_innermost_slice(tmp_path):
    inner = tmp_path / "user" / "swb.slice" / "swb-tree.slice"
    inner.mkdir(parents=True)
    (inner / "cpu.max").write_text("800000 100000\n")
    (inner.parent / "cpu.max").write_text("1600000 100000\n")
    text = "0::/user/swb.slice/swb-tree.slice/run-1.scope\n"
    assert test_repeat.slice_threads(text, tmp_path) == 8
    assert test_repeat.slice_threads("0::/user/swb.slice/run-1.scope", tmp_path) == 16
    assert test_repeat.slice_threads("0::/user/x.scope", tmp_path) == os.cpu_count()


def test_the_build_is_the_one_of_the_other_recipes():
    arguments = test_repeat.cargo_arguments(["zoom", "engine/zoom", "net/swb_net"], "swb/media")
    assert arguments == [
        *("--workspace", "--features", "swb/media"),
        *("--lib", "--bins", "--test", "zoom"),
    ]
    assert test_repeat.cargo_arguments(["zoom"], "") == ["--workspace", "--test", "zoom"]


def test_the_program_is_the_one_that_has_the_test(program):
    lists = '[ "$3" = --list ] && echo "$2: test"'
    engine = program("zoom", lists, "swb-engine")
    automation = program("zoom", "exit 0", "swb-automation")
    assert test_repeat.find([engine, automation], "zoom", "t") is engine
    with pytest.raises(ValueError, match="no test t"):
        test_repeat.find([automation], "zoom", "t")
    both = [engine, program("zoom", lists, "swb-automation")]
    with pytest.raises(ValueError, match="name one"):
        test_repeat.find(both, "zoom", "t")
    assert test_repeat.find(both, "engine/zoom", "t") is engine
