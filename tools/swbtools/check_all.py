"""`just check-all`: every check that a commit needs, with one summary (ADR 0078).

Each check is a recipe of the justfile with its log in `tmp/check/latest/`.
The checks before the tests run in two lanes at the same time: those that use
the debug build, and those that have a build of their own. The tests come after
them, because a compiler beside them makes tests with a time limit fail. Every
check runs, also after one that failed.

The result belongs to the state of the files: the summary names their git tree,
and a file that changed during the run (other than docs
and the list of load-sensitive tests) makes it red.

Only the standard library, so that it runs without the environment of `tools/`.
"""

import argparse
import subprocess
import sys
import threading
import time
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path

from swbtools.jobs import summary
from swbtools.test_run import (
    EXIT_FAILED,
    EXIT_UNDECIDED,
    changed_files,
    minutes,
    new_directory,
    only_run,
    tree_of_files,
)

ROOT = Path(__file__).resolve().parents[2]
RUNS = ROOT / "tmp" / "check"

RUNNER_CHECKS = ("test", "test-media")
"""The checks that use `test_run.py`: `EXIT_UNDECIDED` has its meaning only there."""

SIGINT_CODE = 130
"""The exit code of `just` when Ctrl+C ended its recipe."""

Stage = list[list[str]]
"""Lanes that run at the same time; the checks of a lane run one after another."""


@dataclass
class Result:
    name: str
    code: int
    seconds: float
    log: Path

    @property
    def state(self) -> str:
        if self.code == 0:
            return "ok"
        undecided = self.code == EXIT_UNDECIDED and self.name in RUNNER_CHECKS
        return "UNDECIDED" if undecided else "FAILED"


def stages(media: bool, sanitizers: bool, webgl: bool) -> list[Stage]:
    debug = ["fmt-check", "deny", "lint"]
    own_build = ["tools-check"]
    tests = ["test"]
    if media:
        debug += ["lint-media", "lint-full"]
        tests += ["test-media"]
        if sanitizers:
            own_build += ["media-asan"]
    if webgl:
        debug += ["lint-webgl"]
        tests += ["test-webgl", "hostile-webgl"]
    return [[debug, own_build], [tests]]


def run_check(name: str, directory: Path) -> Result:
    log = directory / f"{name}.log"
    start = time.monotonic()
    with log.open("wb") as file:
        code = subprocess.run(
            ["just", name], cwd=ROOT, stdin=subprocess.DEVNULL, stdout=file, stderr=file
        ).returncode
    return Result(name, code, time.monotonic() - start, log)


def run_stage(stage: Stage, run: Callable[[str], Result]) -> list[Result]:
    """Runs the lanes at the same time and returns the results, lane by lane."""
    results: list[list[Result]] = [[] for _ in stage]
    stopped = threading.Event()

    def lane(index: int) -> None:
        for name in stage[index]:
            if stopped.is_set():
                return
            result = run(name)
            if result.code < 0 or result.code == SIGINT_CODE:  # Ctrl+C: no further check.
                stopped.set()
            results[index].append(result)
            print(f"  {name:14} {result.state:9} {minutes(result.seconds)}", flush=True)

    threads = [
        threading.Thread(target=lane, args=(index,), daemon=True) for index in range(len(stage))
    ]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    if missing := sum(map(len, stage)) - sum(map(len, results)):
        raise RuntimeError(f"{missing} checks did not run")
    return [result for lane_results in results for result in lane_results]


def report(results: list[Result], changed: list[str], tree: str, seconds: float) -> int:
    """Prints what failed and returns the exit code."""
    for result in results:
        if result.code == 0:
            continue
        print(f"\n{result.state}: {result.name}, exit {result.code}; log: {result.log}")
        failures, tail = summary(result.log)
        for line in [*failures, "--- end of the log", *tail] if failures else tail:
            print(f"    {line}")
    if changed:
        print(f"\nFAILED: files changed during the run: {', '.join(changed[:20])}")
    states = {result.state for result in results}
    failed = "FAILED" in states or bool(changed)
    undecided = "UNDECIDED" in states
    state = "FAILED" if failed else "UNDECIDED" if undecided else "PASSED"
    print(f"\n{state}: {len(results)} checks in {minutes(seconds)}, git tree {tree[:12]}")
    if state == "UNDECIDED":
        print("`just retry-undecided` repeats the undecided tests; the other checks passed.")
    if state != "FAILED":
        print(
            f"Before the commit: `git diff --cached --stat {tree[:12]}` may show only docs and"
            " tools/load_sensitive.toml."
        )
    return EXIT_FAILED if failed else EXIT_UNDECIDED if undecided else 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(prog="just check-all")
    parser.add_argument("--media", action="store_true", help="also the checks of `check-media`")
    parser.add_argument(
        "--no-asan", action="store_true", help="with --media: without the sanitizers (CLAUDE.md)"
    )
    parser.add_argument("--webgl", action="store_true", help="also the checks of `check-webgl`")
    args = parser.parse_args(argv)
    if args.no_asan and not args.media:
        parser.error("--no-asan needs --media")
    start = time.monotonic()
    tree = tree_of_files()
    directory = new_directory(RUNS)
    print(f"git tree {tree[:12]}; logs: {directory}", flush=True)
    results = []

    def run(name: str) -> Result:
        return run_check(name, directory)

    media = args.media
    if media:
        results += run_stage([["ffmpeg"]], run)
        if results[0].code != 0:
            print("no FFmpeg: the other media checks do not run")
            media = False
    for stage in stages(media, not args.no_asan, args.webgl):
        results += run_stage(stage, run)
    changed = changed_files(tree, tree_of_files())
    return report(results, changed, tree, time.monotonic() - start)


if __name__ == "__main__":
    with only_run(RUNS):
        sys.exit(main(sys.argv[1:]))
