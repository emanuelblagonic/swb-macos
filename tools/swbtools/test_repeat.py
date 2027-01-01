"""`just repeat FILE TEST [FILE TEST]...`: does a test pass every time, alone
and on a busy machine? The proof for a repaired load-sensitive test
(`tools/load_sensitive.toml`, docs/testing.md "Tests in parallel").

It builds like `just test-crates` (`test_run.py`), then runs each test
`ALONE` times alone, and `LOADED` times while busy loops, one for each CPU
thread of the slice, run in the same slice (`tools/low`, ADR 0078). A test
that takes longer than `LONG_S` runs `ALONE_LONG` and `LOADED_LONG` times.

FILE is a test file (`slow_replay`) or a program as the list names it
(`engine/slow_replay`; unit tests: `net/swb_net`).

Only the standard library, as `test_run.py`.
"""

import argparse
import os
import signal
import subprocess
import sys
import time
from collections.abc import Iterator
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from dataclasses import dataclass, field
from pathlib import Path

from swbtools import test_run
from swbtools.test_run import Program

ALONE, LOADED = 20, 10
LONG_S = 20.0
ALONE_LONG, LOADED_LONG = 5, 3

BUSY_LOOP = """
import os, sys
while os.getppid() == int(sys.argv[1]):
    for _ in range(1_000_000):
        pass
"""
"""It ends with its parent, also when a signal kills the parent."""


@dataclass
class Series:
    """The runs of one test in one condition."""

    runs: int
    passed: int = 0
    message: str = ""
    """Of the first failure."""
    slowest: float = 0.0

    @property
    def ok(self) -> bool:
        return self.passed == self.runs


@dataclass
class Result:
    label: str
    alone: Series
    loaded: Series = field(default_factory=lambda: Series(0))

    @property
    def ok(self) -> bool:
        return self.alone.ok and self.loaded.ok


def slice_threads(cgroup: str, root: Path = Path("/sys/fs/cgroup")) -> int:
    """The CPU threads that the slice of this process may use: the quota of the
    innermost `swb*.slice` in `cgroup` (the text of `/proc/self/cgroup`), or all threads of
    the machine without one."""
    every = os.cpu_count() or 1
    path = cgroup.strip().rpartition("::")[2]
    parts = Path(path.lstrip("/")).parts
    slices = [i for i, part in enumerate(parts) if part.startswith("swb") and ".slice" in part]
    if not slices:
        return every
    try:
        text = root.joinpath(*parts[: slices[-1] + 1], "cpu.max").read_text()
        quota, period = text.split()
        return every if quota == "max" else max(1, round(int(quota) / int(period)))
    except (OSError, ValueError):
        return every


@contextmanager
def busy_loops(count: int) -> Iterator[None]:
    """`count` processes that use a CPU thread each. They end with the block,
    also after an error or Ctrl-C."""
    loops: list[subprocess.Popen] = []
    try:
        for _ in range(count):
            command = [sys.executable, "-c", BUSY_LOOP, str(os.getpid())]
            loops.append(subprocess.Popen(command, stdin=subprocess.DEVNULL))
        yield
        if any(loop.poll() is not None for loop in loops):
            raise RuntimeError("a busy loop ended early: the runs under load do not count")
    finally:
        for loop in loops:
            loop.kill()
        for loop in loops:
            loop.wait()


def repeat(program: Program, test: str, runs: int, jobs: int, logs: Path, kind: str) -> Series:
    """Runs one test `runs` times, `jobs` at a time."""
    series = Series(runs)

    def one(number: int) -> tuple[test_run.Outcome, str]:
        log = logs / f"{test_run.file_name(f'{program.label} {test}')}.{kind}-{number + 1}.log"
        outcome = test_run.run(program, ["--exact", test], log)
        return outcome, log.read_text(errors="replace")

    with ThreadPoolExecutor(jobs) as pool:
        for outcome, output in pool.map(one, range(runs)):
            series.slowest = max(series.slowest, outcome.seconds)
            if outcome.ok and outcome.passed == 1:
                series.passed += 1
            elif not series.message:
                series.message = test_run.message_of(output, test)
    return series


def check(program: Program, test: str, jobs: int, threads: int, logs: Path) -> Result:
    """Both series of one test."""
    first = repeat(program, test, 1, 1, logs, "first")
    long = first.slowest > LONG_S
    alone, loaded = (ALONE_LONG, LOADED_LONG) if long else (ALONE, LOADED)
    rest = repeat(program, test, alone - 1, 1 if long else jobs, logs, "alone")
    series = Series(
        alone,
        first.passed + rest.passed,
        first.message or rest.message,
        max(first.slowest, rest.slowest),
    )
    result = Result(f"{program.label} {test}", series)
    with busy_loops(threads):
        result.loaded = repeat(program, test, loaded, 1, logs, "load")
    return result


def text_of(result: Result) -> str:
    alone, loaded = result.alone, result.loaded
    lines = [
        f"{'ok' if result.ok else 'FAILED'}: {result.label}: {alone.passed} of {alone.runs} alone"
        f" (at most {alone.slowest:.1f} s), {loaded.passed} of {loaded.runs} under load"
        f" (at most {loaded.slowest:.1f} s)"
    ]
    lines += [
        f"    first failure {kind}: {series.message}"
        for kind, series in (("alone", alone), ("under load", loaded))
        if not series.ok
    ]
    return "\n".join(lines)


def cargo_arguments(files: list[str], features: str) -> list[str]:
    """The arguments of `cargo test` that build the programs `files`, in the
    whole workspace, so that they are the ones of the other recipes."""
    names = [file.rpartition("/")[2] for file in files]
    tests = sorted({name for name in names if not name.startswith("swb")})
    return [
        "--workspace",
        *(["--features", features] if features else []),
        *(["--lib", "--bins"] if any(name.startswith("swb") for name in names) else []),
        *(part for name in tests for part in ("--test", name)),
    ]


def has_test(program: Program, test: str) -> bool:
    listing = subprocess.run(
        [*program.argv, "--exact", test, "--list"],
        cwd=program.cwd,
        env=program.environ,
        capture_output=True,
        text=True,
    )
    return f"{test}: test" in listing.stdout.splitlines()


def find(programs: list[Program], file: str, test: str) -> Program:
    """The program of FILE that has the test TEST."""
    named = [p for p in programs if file in (p.name, p.label)]
    found = [program for program in named if has_test(program, test)]
    if len(found) == 1:
        return found[0]
    if found:
        raise ValueError(f"{file} {test}: in {', '.join(p.label for p in found)}: name one")
    raise ValueError(f"no test {test} in {file}")


def stop(_signal: int, _frame: object) -> None:
    raise SystemExit(130)


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(prog="just repeat")
    parser.add_argument("--features", default="", help="for example swb/media")
    parser.add_argument(
        "--jobs", type=int, default=1, help="short runs alone at a time (default: 1)"
    )
    parser.add_argument("pairs", nargs="+", metavar="FILE TEST")
    args = parser.parse_args(argv)
    if len(args.pairs) % 2 or args.jobs < 1:
        parser.error("a TEST for each FILE, and at least 1 job")
    pairs = list(zip(args.pairs[::2], args.pairs[1::2], strict=True))
    signal.signal(signal.SIGTERM, stop)
    programs = test_run.record(cargo_arguments([file for file, _ in pairs], args.features))
    if isinstance(programs, int):
        print(f"the build failed (exit {programs})")
        return test_run.EXIT_FAILED
    try:
        tests = [(find(programs, file, test), test) for file, test in pairs]
    except ValueError as error:
        print(error, file=sys.stderr)
        return 2
    logs = test_run.ROOT / "tmp" / "test-repeat"
    # Not emptied: another `just repeat` can run beside this one.
    logs.mkdir(parents=True, exist_ok=True)
    threads = slice_threads(Path("/proc/self/cgroup").read_text())
    how = "one at a time" if args.jobs == 1 else f"{args.jobs} AT A TIME, so not really alone"
    print(f"runs alone: {how}; load: {threads} busy loops; logs: {logs}", flush=True)
    start = time.monotonic()
    good = True
    for program, test in tests:
        result = check(program, test, args.jobs, threads, logs)
        good &= result.ok
        print(text_of(result), flush=True)
    print(f"{len(tests)} tests in {test_run.minutes(time.monotonic() - start)}")
    return 0 if good else test_run.EXIT_FAILED


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
