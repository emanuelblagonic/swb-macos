"""The parallel test runner (tools/swbtools/test_run.py): the parts that need no cargo, and
runs of small scripts in place of test programs."""

import json
import os
import re
import stat
import subprocess
import time
from dataclasses import asdict
from pathlib import Path

import pytest

from swbtools import paths, test_run
from swbtools.jobs import start_ticks
from swbtools.test_run import Attempt, Listed, Program, Result, Retry, Verdict

PASSED = """running 3 tests
test a ... ok
test b ... ok
test d ... ignored

test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.01s
"""

FAILED = """running 3 tests
test a ... ok
test m::b ... some output FAILED
test c ... FAILED

failures:

---- m::b stdout ----

thread 'm::b' (12) panicked at crates/x/tests/y.rs:20:9:
assertion `left == right` failed: the log
  left: 1

---- c stdout ----

thread 'c' (13) panicked at crates/x/tests/y.rs:40:9:
the limit

failures:
    c
    m::b

test result: FAILED. 1 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s
"""


def test_the_output_of_libtest_gives_the_counts_and_the_failed_tests():
    assert test_run.parse(PASSED) == (2, 1, [], True)
    assert test_run.parse(FAILED) == (1, 0, ["c", "m::b"], True)


def test_an_output_without_a_result_line_is_not_complete():
    assert test_run.parse("running 2 tests\ntest a ... ok\n")[3] is False
    # The names and the count must agree.
    assert test_run.parse(FAILED.replace("    c\n", ""))[3] is False


def test_the_message_is_the_one_of_the_test():
    assert test_run.message_of(FAILED, "m::b").startswith("crates/x/tests/y.rs:20:9: assertion")
    assert test_run.message_of(FAILED, "c") == "crates/x/tests/y.rs:40:9: the limit"
    assert test_run.message_of("memory allocation failed\n", None) == "memory allocation failed"


@pytest.mark.parametrize(
    ("attempts", "listed", "expected"),
    [
        ([(True, False)], True, Verdict.LISTED),
        ([(False, False), (True, True)], True, Verdict.LISTED),
        ([(True, False)], False, Verdict.NOT_LISTED),
        ([(False, False)] * 3, True, Verdict.FAILED),
        ([(False, False)] * 3, False, Verdict.FAILED),
        ([(False, False), (False, True), (False, False)], False, Verdict.UNDECIDED),
    ],
)
def test_the_verdict_of_the_runs_alone(attempts, listed, expected):
    assert test_run.verdict([Attempt(*attempt) for attempt in attempts], listed) is expected


def test_the_machine_is_busy_when_others_leave_few_threads():
    assert not test_run.is_busy(12, 20)
    assert test_run.is_busy(12.5, 20)
    # A small machine (CI) needs half of its threads.
    assert not test_run.is_busy(2, 4) and test_run.is_busy(2.5, 4)


def target(name: str, *features: str) -> dict:
    return {"name": name, "kind": ["test"], "required-features": [*features]}


def test_some_crates_are_built_with_the_features_of_the_workspace(capsys):
    library = {"name": "swb_web", "kind": ["lib"]}
    crates = {
        "swb-web": [library, target("streams"), target("webgl")],
        "swb-engine": [target("webgl", "webgl"), target("zoom")],
        "swb-css": [target("matching")],
        "libc": [target("build")],
    }
    metadata = {
        "packages": [{"name": n, "id": n, "targets": targets} for n, targets in crates.items()],
        "workspace_members": ["swb-web", "swb-engine", "swb-css"],
        "resolve": {"nodes": [{"id": n, "features": []} for n in crates]},
    }
    arguments = test_run.crate_arguments(metadata, ["swb-web", "swb-engine"])
    assert arguments == ["--workspace", "--lib", "--bins", "--test", "streams", "--test", "zoom"]
    assert "webgl" in capsys.readouterr().out
    for unknown in ("swb-nothing", "libc"):
        with pytest.raises(ValueError, match=unknown):
            test_run.crate_arguments(metadata, [unknown])
    # With the feature on, the test file runs.
    metadata["resolve"]["nodes"][1]["features"] = ["webgl"]
    assert "webgl" in test_run.crate_arguments(metadata, ["swb-engine"])
    assert [test_run.crate_name(n) for n in ("web", "swb-web", "swb")] == ["swb-web"] * 2 + ["swb"]


# --- Runs ----------------------------------------------------------------------


@pytest.fixture
def program(tmp_path, monkeypatch):
    """Makes a program out of a shell script; `run-capped` is a script that only runs it."""
    root = tmp_path / "root"
    (root / ".cargo").mkdir(parents=True)
    monkeypatch.setattr(test_run, "ROOT", root)

    def write(path: Path, text: str) -> Path:
        path.write_text(f"#!/usr/bin/env bash\n{text}")
        path.chmod(path.stat().st_mode | stat.S_IXUSR)
        return path

    write(root / ".cargo" / "run-capped", 'exec "$@"\n')

    def make(name: str, text: str) -> Program:
        path = write(tmp_path / name, text)
        return Program("swb-web", name, [str(path)], str(tmp_path), {"PATH": "/usr/bin:/bin"})

    return make


def script(output: str, code: int) -> str:
    return f"cat <<'END'\n{output}END\nexit {code}\n"


def test_every_program_runs_and_failures_run_again_alone(program, tmp_path):
    one = "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured\n"
    programs = [
        program("good", script(PASSED, 0)),
        # `c` passes alone, `m::b` never.
        program(
            "bad",
            f'if [ "$2" = c ]; then\n{script(one, 0)}fi\n{script(FAILED, 101)}',
        ),
        program("crash", "echo 'memory allocation failed'\nexit 134\n"),
    ]
    outcomes = test_run.run_parallel(programs, 2, lambda _: [], tmp_path)
    assert {label: outcome.ok for label, outcome in outcomes.items()} == {
        "web/good": True,
        "web/bad": False,
        "web/crash": False,
    }
    retries = [r for p in programs for r in test_run.failures_of(p, outcomes[p.label])]
    assert [retry.test for retry in retries] == ["c", "m::b", None]
    for retry in retries:
        test_run.run_alone(retry, 2, False, tmp_path)
    assert retries[0].verdict is Verdict.NOT_LISTED and len(retries[0].attempts) == 1
    # Without a quiet machine the other two stay undecided.
    for retry in retries[1:]:
        assert retry.verdict in (Verdict.FAILED, Verdict.UNDECIDED) and len(retry.attempts) == 2


def test_a_program_that_crashes_after_its_result_runs_again_as_a_whole(program, tmp_path):
    bad = program("bad", script(FAILED, 0).replace("exit 0", "kill -SEGV $$"))
    outcome = test_run.run(bad, [], tmp_path / "log")
    assert outcome.failed == ["c", "m::b"] and outcome.code not in (0, test_run.LIBTEST_FAILED)
    assert [retry.test for retry in test_run.failures_of(bad, outcome)] == [None]


def test_a_program_over_the_time_limit_is_killed_with_its_children(program, tmp_path, monkeypatch):
    monkeypatch.setattr(test_run, "PROGRAM_LIMIT_S", 2)
    slow = program("slow", f"sleep 987 &\necho $! >{tmp_path}/child\nwait\n")
    assert not test_run.run(slow, [], tmp_path / "log").ok
    child = int((tmp_path / "child").read_text())
    deadline = time.monotonic() + 10
    while start_ticks(child) is not None and time.monotonic() < deadline:
        time.sleep(0.01)
    assert start_ticks(child) is None


def test_a_program_stays_in_the_process_group_of_the_runner(program, tmp_path):
    shown = program("group", f"ps -o pgid= -p $$\n{script(PASSED, 0)}")
    test_run.run(shown, [], tmp_path / "log")
    assert int((tmp_path / "log").read_text().split()[0]) == os.getpgrp()


def test_a_run_alone_that_runs_no_test_does_not_pass(program, tmp_path):
    none = "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured\n"
    renamed = program("renamed", script(none, 0))
    retry = Retry(renamed, "gone", "", test_run.stamp(renamed))
    test_run.run_alone(retry, 1, True, tmp_path)
    assert not retry.attempts[0].passed


def test_a_program_that_exits_well_without_a_result_is_a_failure(program, tmp_path):
    silent = program("silent", "exit 0\n")
    outcome = test_run.run(silent, [], tmp_path / "log")
    assert not outcome.ok
    assert [retry.test for retry in test_run.failures_of(silent, outcome)] == [None]


def test_a_test_that_runs_alone_is_left_out_of_the_parallel_run(program, tmp_path):
    echo = program("echo", f'echo "args: $*"\n{script(PASSED, 0)}')
    test_run.run_parallel([echo], 1, lambda _: ["m::x", "y"], tmp_path)
    assert "args: --exact --skip m::x --skip y" in (tmp_path / "web_echo.log").read_text()


def test_the_result_file_keeps_the_verdicts(program, tmp_path):
    good = program("good", script(PASSED, 0))
    retry = Retry(good, "a", "why", test_run.stamp(good), [Attempt(False, True)])
    result = Result(0, [retry])
    test_run.write_result(tmp_path, result)
    assert test_run.read_result(tmp_path) == result


@pytest.fixture
def tree(tmp_path, monkeypatch):
    """A repository in place of the real one, on a quiet machine."""
    root = tmp_path / "root"
    monkeypatch.setattr(test_run, "ROOT", root)
    monkeypatch.setattr(test_run, "RUNS", root / "tmp" / "test-run")
    monkeypatch.setattr(test_run, "LOAD_SENSITIVE", root / "list.toml")
    monkeypatch.setattr(test_run, "wait_until_quiet", lambda: True)
    monkeypatch.setattr(test_run, "is_busy", lambda others, threads: False)
    root.mkdir(exist_ok=True)
    (root / "tmp").mkdir()
    cargo = tmp_path / "cargo"
    cargo.write_text(f'#!/bin/sh\necho "$@" >>{root}/tmp/cargo\nexit ${{CARGO_CODE:-0}}\n')
    cargo.chmod(0o755)
    monkeypatch.setenv("PATH", f"{tmp_path}:{os.environ['PATH']}")
    (root / ".gitignore").write_text("/tmp\n")
    (root / "list.toml").write_text("")
    for command in (["init", "--quiet"], ["add", "--all"]):
        subprocess.run(["git", "-C", str(root), *command], check=True)
    return root


def a_run(
    name: str, retries: list[Retry] | None = None, doc_code: int = 0, tests: str = "--workspace"
) -> Path:
    directory = test_run.RUNS / name
    directory.mkdir(parents=True)
    start = test_run.Start(test_run.tree_of_files(), [], [tests])
    (directory / "start.json").write_text(json.dumps(asdict(start)))
    test_run.write_result(directory, Result(doc_code, retries or []))
    return directory


ONE = "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured\n"


def undecided(program: Program, test: str) -> Retry:
    return Retry(program, test, "why", test_run.stamp(program))


def test_undecided_tests_of_every_run_of_these_files_run_again(program, tree, capsys):
    good, bad = program("good", script(ONE, 0)), program("bad", script(FAILED, 101))
    a_run("1", [undecided(good, "a")])
    # A later run of other tests does not hide the first.
    a_run("2", tests="--features=swb/media")
    assert test_run.retry_undecided() == test_run.EXIT_FAILED
    assert "NOT LISTED: web/good a (1 of 1 alone)" in capsys.readouterr().out
    (tree / "list.toml").write_text('[[test]]\nprogram = "web/good"\nname = "a"\n')
    a_run("3", [undecided(good, "a")])
    assert test_run.retry_undecided() == 0
    a_run("4", [undecided(bad, "c")])
    assert test_run.retry_undecided() == test_run.EXIT_FAILED


def test_a_later_run_of_the_same_tests_replaces_the_first(program, tree):
    a_run("1", [undecided(program("bad", script(FAILED, 101)), "c")], doc_code=101)
    a_run("2")
    assert test_run.retry_undecided() == 0


def test_the_build_of_the_run_comes_back_first(program, tree, monkeypatch, capsys):
    good = program("good", script(ONE, 0))
    a_run("1", [undecided(good, "a")])
    monkeypatch.setenv("CARGO_CODE", "1")
    assert test_run.retry_undecided() == test_run.EXIT_FAILED
    assert "the build for 1 failed" in capsys.readouterr().out
    monkeypatch.delenv("CARGO_CODE")
    Path(good.argv[0]).write_text("another build")
    assert test_run.retry_undecided() == test_run.EXIT_FAILED
    assert "built again since the test run" in capsys.readouterr().out
    assert (tree / "tmp" / "cargo").read_text().split("\n")[0].endswith("--workspace --no-run")


def test_failed_doc_tests_stay_a_failure(tree):
    a_run("1", doc_code=101)
    assert test_run.retry_undecided() == test_run.EXIT_FAILED


def test_a_run_without_an_end_is_a_failure(tree, capsys):
    a_run("1")
    (a_run("2", tests="--features=swb/media") / "result.json").unlink()
    assert test_run.retry_undecided() == test_run.EXIT_FAILED
    assert "a run did not end, run its tests again: 2" in capsys.readouterr().out


def test_a_run_of_other_files_does_not_count(tree, capsys):
    a_run("1")
    (tree / "README.md").write_text("docs may change")
    assert test_run.retry_undecided() == 0
    (tree / "lib.rs").write_text("fn f() {}")
    assert test_run.retry_undecided() == 2
    assert "files changed since: lib.rs" in capsys.readouterr().out


def test_two_runs_at_the_same_time_are_refused(tmp_path):
    with (
        test_run.only_run(tmp_path),
        pytest.raises(SystemExit, match="another run"),
        test_run.only_run(tmp_path),
    ):
        pass
    with test_run.only_run(tmp_path):
        pass


def test_ci_shows_the_output_of_a_failed_test(program, tmp_path, monkeypatch, capsys):
    bad = program("bad", script(FAILED, 101))
    outcome = test_run.run(bad, [], tmp_path / "log")
    test_run.failures_of(bad, outcome)
    assert capsys.readouterr().out == ""
    monkeypatch.setenv("CI", "true")
    test_run.failures_of(bad, outcome)
    assert "--- web/bad m::b\n" in (text := capsys.readouterr().out) and "left: 1" in text


def test_only_directories_of_runs_are_deleted(tree, monkeypatch):
    names = [f"2026010{day}-000000" for day in range(1, 8)]
    for name in [*names, "record-1", "other"]:
        (test_run.RUNS / name).mkdir(parents=True)
    directory = test_run.new_directory(test_run.RUNS)
    kept = [path.name for path in test_run.kept_runs(test_run.RUNS)]
    assert kept == [*names[-(test_run.KEPT_RUNS - 1) :], directory.name]
    assert (test_run.RUNS / "record-1").exists() and (test_run.RUNS / "other").exists()


@pytest.mark.parametrize(
    ("verdicts", "code"),
    [
        ([], 0),
        ([Verdict.LISTED], 0),
        ([Verdict.LISTED, Verdict.UNDECIDED], test_run.EXIT_UNDECIDED),
        ([Verdict.NOT_LISTED], test_run.EXIT_FAILED),
        ([Verdict.UNDECIDED, Verdict.FAILED], test_run.EXIT_FAILED),
    ],
)
def test_only_listed_tests_that_pass_alone_count_as_passed(program, verdicts, code, capsys):
    good = program("good", script(PASSED, 0))
    retries = [Retry(good, f"t{n}", "why", [], verdict=v) for n, v in enumerate(verdicts)]
    assert test_run.report(retries, []) == code
    assert test_run.report(retries, [Path("run")]) == test_run.EXIT_FAILED
    text = capsys.readouterr().out
    assert all(f"{v}: web/good t{n}" in text for n, v in enumerate(verdicts))


def test_the_recorder_writes_what_cargo_gives_a_program(tmp_path):
    recorder = paths.repo_root() / "tools" / "record-runner"
    environ = {
        "PATH": "/usr/bin:/bin",
        "SWB_RECORD_DIR": str(tmp_path),
        "CARGO_PKG_NAME": "swb-web",
        "CARGO_TARGET_X_RUNNER": "x",
        "WITH_LINES": "a\nb",
    }
    program = "/t/debug/deps/streams-0123456789abcdef"
    subprocess.run([recorder, program, "a b", "--x"], cwd="/usr", env=environ, check=True)
    (entry,) = tmp_path.iterdir()
    record = test_run.read_record(entry, set())
    assert (record.label, record.cwd) == ("web/streams", "/usr")
    assert record.argv == [program, "a b", "--x"]
    assert record.environ["WITH_LINES"] == "a\nb"
    assert test_run.read_record(entry, {Path(program).name}).label == "web/streams-bin"
    assert not {"SWB_RECORD_DIR", "CARGO_TARGET_X_RUNNER"} & record.environ.keys()


# --- The list ------------------------------------------------------------------


def source_files(entry: Listed) -> list[Path]:
    """The files that can hold the test of an entry."""
    crate, _, name = entry.program.partition("/")
    root = paths.repo_root() / "crates" / crate
    if name in (f"swb_{crate.replace('-', '_')}", crate, "swb"):
        return [*(root / "src").rglob("*.rs")]
    return [root / "tests" / f"{name}.rs", *(root / "tests" / name).rglob("*.rs")]


def test_every_entry_of_the_list_is_a_test_that_exists():
    entries = test_run.load_list(test_run.LOAD_SENSITIVE)
    assert entries
    assert len({(entry.program, entry.test) for entry in entries}) == len(entries)
    for entry in entries:
        # Not `fn NAME`: a macro makes some of the tests.
        function = re.compile(rf"\b{re.escape(entry.test.rpartition('::')[2])}\b")
        files = [path for path in source_files(entry) if path.is_file()]
        assert any(function.search(path.read_text()) for path in files), entry
