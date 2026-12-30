"""`just test-crates`, `just retry-undecided` and `just t-lib`: the Rust test
programs of the workspace, several at a time (ADR 0078).

`cargo test` runs one test program after another. Here cargo builds them and
passes each to a runner that only records it (`tools/record-runner`): the
program, its directory and its environment are those of `cargo test`. Then

1. the programs run `--jobs` at a time, the longest first, each with the CPU
   threads and the memory limit of `.cargo/run-capped`;
2. the tests that `tools/load_sensitive.toml` marks with `alone` run one
   after another;
3. each test that failed runs again alone, up to `ATTEMPTS` times, and gets a
   verdict (`Verdict`);
4. cargo runs the doc tests.

A program that recorded no result, or ended without its result line, is a
failure. Logs and `result.json`: `tmp/test-run/latest/`.

Only the standard library, so that it runs without the environment of
`tools/`.
"""

import argparse
import contextlib
import json
import os
import re
import resource
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import tomllib
from collections.abc import Callable, Iterable
from concurrent.futures import ThreadPoolExecutor
from dataclasses import asdict, dataclass, field
from enum import StrEnum
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
RUNS = ROOT / "tmp" / "test-run"
LOAD_SENSITIVE = ROOT / "tools" / "load_sensitive.toml"

JOBS = 6
"""Programs at a time."""

CPUS = 8
"""CPU threads that one program sees (`available_parallelism`)."""

ATTEMPTS = 3
"""How often a failed test runs again alone."""

MANY_FAILURES = 30
"""From this many failed tests on, each runs again only once: the cause is
then a change, not the load."""

PROGRAM_LIMIT_S = 30 * 60.0
"""A program that runs longer is killed."""

FREE_THREADS = 8
"""The machine is busy when other programs leave fewer threads free."""

QUIET_S = 60.0
"""`retry-undecided` waits until the machine is quiet for this long,"""

GIVE_UP_S = 6 * 3600.0
"""and ends after this time without it."""

KEPT_RUNS = 5

EXIT_FAILED, EXIT_UNDECIDED = 1, 3

LIBTEST_FAILED = 101
"""The exit code of a test program with failed tests."""

RESULT_LINE = re.compile(
    r"^test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;", re.MULTILINE
)


RUNNING = re.compile(r"^     Running (?:unittests )?(\S+) \((.*)\)$")
"""Cargo's line for a test program: its source file and its path."""


class Verdict(StrEnum):
    """What the runs of a failed test alone say."""

    LISTED = "passed alone"
    """Passed alone, and the list of load-sensitive tests has it: it counts as
    passed."""
    NOT_LISTED = "NOT LISTED"
    """Passed alone, but the list does not have it: somebody must say why it
    failed."""
    FAILED = "REAL FAILURE"
    UNDECIDED = "UNDECIDED"
    """Failed alone, but other programs kept the machine busy."""


@dataclass(frozen=True)
class Program:
    """One recorded test program."""

    crate: str
    name: str
    argv: list[str]
    cwd: str
    environ: dict[str, str]

    @property
    def label(self) -> str:
        return f"{self.crate.removeprefix('swb-')}/{self.name}"


@dataclass
class Outcome:
    """One run of a program."""

    code: int
    seconds: float
    log: str
    passed: int = 0
    ignored: int = 0
    failed: list[str] = field(default_factory=list)
    complete: bool = True
    """Whether the result line is there."""

    @property
    def ok(self) -> bool:
        return self.code == 0 and self.complete and not self.failed


@dataclass
class Attempt:
    passed: bool
    busy: bool


@dataclass
class Retry:
    """A test that failed, and what its runs alone gave. Without `test`, the
    whole program (it crashed, or did not print its result)."""

    program: Program
    test: str | None
    message: str
    stamp: list[int]
    attempts: list[Attempt] = field(default_factory=list)
    verdict: Verdict = Verdict.UNDECIDED

    @property
    def label(self) -> str:
        return f"{self.program.label} {self.test or '(the whole program)'}"


@dataclass(frozen=True)
class Listed:
    """An entry of `tools/load_sensitive.toml`."""

    program: str
    test: str
    alone: bool


def load_list(path: Path) -> list[Listed]:
    entries = tomllib.loads(path.read_text()).get("test", [])
    return [Listed(e["program"], e["name"], e.get("alone", False)) for e in entries]


def is_listed(listed: Iterable[Listed], program: Program, test: str | None) -> bool:
    return any(entry.program == program.label and entry.test == test for entry in listed)


# --- What cargo would run -------------------------------------------------


def host_triple() -> str:
    text = subprocess.run(["rustc", "-vV"], capture_output=True, text=True, check=True).stdout
    return next(line.split()[1] for line in text.splitlines() if line.startswith("host:"))


def split_zero(data: bytes) -> list[str]:
    return [os.fsdecode(part) for part in data.split(b"\0")[:-1]]


def read_record(entry: Path, binaries: set[str]) -> Program:
    """One directory that `tools/record-runner` wrote. `binaries` has the file names of the
    unit tests of commands: `-bin` tells them from those of the library of their crate."""
    pairs = (item.partition("=") for item in split_zero((entry / "environ").read_bytes()))
    environ = {key: value for key, _, value in pairs}
    argv = split_zero((entry / "argv").read_bytes())
    file = Path(argv[0]).name
    name = re.sub(r"-[0-9a-f]{16}$", "", file) + ("-bin" if file in binaries else "")
    drop = ("SWB_RECORD_DIR",)
    clean = {k: v for k, v in environ.items() if k not in drop and not k.endswith("_RUNNER")}
    crate = environ.get("CARGO_PKG_NAME", "?")
    return Program(crate, name, argv, (entry / "cwd").read_text().rstrip("\n"), clean)


def workspace_metadata(cargo_args: list[str]) -> dict:
    """`cargo metadata` with the features that `cargo_args` select."""
    command = ["cargo", "metadata", "--format-version", "1", "--locked", *cargo_args]
    text = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, text=True, check=True).stdout
    return json.loads(text)


def crate_arguments(metadata: dict, crates: list[str]) -> list[str]:
    """The arguments of `cargo test` that build the test programs of `crates`
    with the features of the whole workspace: `--workspace` with the names of
    the test files (`-p CRATE` would build another set of dependencies)."""
    members = set(metadata["workspace_members"])
    packages = [package for package in metadata["packages"] if package["id"] in members]
    features = {node["id"]: set(node["features"]) for node in metadata["resolve"]["nodes"]}
    names = {package["name"] for package in packages}
    if unknown := [crate for crate in crates if crate not in names]:
        raise ValueError(f"no such crate: {', '.join(unknown)}")
    wanted, gated = set(), set()
    for package in packages:
        for target in package["targets"]:
            if target["kind"] != ["test"]:
                continue
            if not features[package["id"]].issuperset(target.get("required-features", [])):
                gated.add(target["name"])
            elif package["name"] in crates:
                wanted.add(target["name"])
    # `--test NAME` means this file of every crate, and cargo refuses one that
    # needs a feature that is off. Such a pair (`webgl`) has no tests without it.
    if both := sorted(wanted & gated):
        print(f"not run here, only in a build with their feature: {', '.join(both)}")
    names = sorted(wanted - gated)
    return [
        "--workspace",
        "--lib",
        "--bins",
        *(part for name in names for part in ("--test", name)),
    ]


def crate_name(text: str) -> str:
    return text if text == "swb" or text.startswith("swb-") else f"swb-{text}"


def record(cargo_args: list[str]) -> list[Program] | int:
    """Builds the test programs and records them, or returns the exit code of a
    failed build."""
    with tempfile.TemporaryDirectory(prefix="swb-record-") as directory:
        return record_in(Path(directory), cargo_args)


def record_in(directory: Path, cargo_args: list[str]) -> list[Program] | int:
    runner = f"CARGO_TARGET_{host_triple().upper().replace('-', '_')}_RUNNER"
    environ = os.environ | {
        "SWB_RECORD_DIR": str(directory),
        runner: str(ROOT / "tools" / "record-runner"),
    }
    command = ["cargo", "test", "--locked", *cargo_args]
    process = subprocess.Popen(command, cwd=ROOT, env=environ, stderr=subprocess.PIPE, text=True)
    binaries = set()
    for line in process.stderr or ():
        # The programs do not run yet.
        if not (started := RUNNING.match(line)):
            print(line, end="", flush=True)
        elif not started[1].startswith("tests/") and started[1] != "src/lib.rs":
            binaries.add(Path(started[2]).name)
    if (code := process.wait()) != 0:
        return code
    programs = [read_record(entry, binaries) for entry in directory.iterdir()]
    return sorted(programs, key=lambda program: program.label)


# --- Runs -----------------------------------------------------------------


def parse(output: str) -> tuple[int, int, list[str], bool]:
    """Passed, ignored, the names of the failed tests, and whether the result
    line is there. libtest lists the failed tests again after the last
    `failures:`; their own lines can hold output of the test."""
    results = RESULT_LINE.findall(output)
    if not results:
        return 0, 0, [], False
    passed, failed, ignored = (int(text) for text in results[-1])
    if failed == 0:
        return passed, ignored, [], True
    block = output.rpartition("\nfailures:\n")[2]
    names = re.findall(r"^    (\S.*)$", block.partition("\ntest result:")[0], re.MULTILINE)
    return passed, ignored, names, len(names) == failed


def message_of(output: str, test: str | None) -> str:
    """The line that says why a test failed: the panic message of its part of
    the output, or the last line."""
    part = output
    if test is not None and (mark := f"---- {test} stdout ----") in output:
        part = re.split(r"\n(?:---- |failures:\n)", output.partition(mark)[2], maxsplit=1)[0]
    lines = part.splitlines()
    for index, line in enumerate(lines):
        if "panicked at " in line:
            text = " ".join(lines[index + 1 : index + 3]).strip()
            return f"{line.partition('panicked at ')[2]} {text}"[:300]
    return next((line for line in reversed(lines) if line.strip()), "(no output)")[:300]


def kill_tree(pid: int) -> None:
    """Kills a process and its children."""
    for file in Path(f"/proc/{pid}/task").glob("*/children"):
        with contextlib.suppress(OSError):
            for child in file.read_text().split():
                kill_tree(int(child))
    with contextlib.suppress(ProcessLookupError):
        os.kill(pid, signal.SIGKILL)


def run(program: Program, arguments: list[str], log: Path) -> Outcome:
    """Runs a program with its output in `log`. It stays in the process group of the runner, so
    that `just stop-job` and Ctrl+C end it too."""
    environ = program.environ | {"SWB_CPUS": str(CPUS)}
    command = [str(ROOT / ".cargo" / "run-capped"), *program.argv, *arguments]
    start = time.monotonic()
    with log.open("wb") as file:
        process = subprocess.Popen(
            command,
            cwd=program.cwd,
            env=environ,
            stdin=subprocess.DEVNULL,
            stdout=file,
            stderr=subprocess.STDOUT,
        )
        try:
            code = process.wait(PROGRAM_LIMIT_S)
        except subprocess.TimeoutExpired:
            kill_tree(process.pid)
            code = process.wait()
    seconds = time.monotonic() - start
    passed, ignored, failed, complete = parse(log.read_text(errors="replace"))
    return Outcome(code, seconds, str(log), passed, ignored, failed, complete)


def cpu_seconds() -> float:
    """The CPU time that all programs used since boot, in seconds."""
    fields = [int(text) for text in Path("/proc/stat").read_text().splitlines()[0].split()[1:9]]
    user, nice, system, _idle, _iowait, irq, softirq, _steal = fields
    return (user + nice + system + irq + softirq) / os.sysconf("SC_CLK_TCK")


class Load:
    """How many threads the other programs use while something of ours runs."""

    def __init__(self) -> None:
        self.start = (time.monotonic(), cpu_seconds(), self.own())

    @staticmethod
    def own() -> float:
        usage = resource.getrusage(resource.RUSAGE_CHILDREN)
        return usage.ru_utime + usage.ru_stime

    def others(self) -> float:
        wall = max(time.monotonic() - self.start[0], 0.01)
        return max(0.0, (cpu_seconds() - self.start[1] - (self.own() - self.start[2])) / wall)


def is_busy(others: float, threads: int) -> bool:
    return threads - others < min(FREE_THREADS, threads / 2)


def verdict(attempts: list[Attempt], listed: bool) -> Verdict:
    if any(attempt.passed for attempt in attempts):
        return Verdict.LISTED if listed else Verdict.NOT_LISTED
    if any(attempt.busy for attempt in attempts):
        return Verdict.UNDECIDED
    return Verdict.FAILED


def stamp(program: Program) -> list[int]:
    """Size and time of the program's file, and of the command that its crate builds (the tests
    of `swb` start it): a later run must not use another build of them."""
    file = Path(program.argv[0])
    command = file.parent.parent / program.crate
    statuses = [path.stat() for path in (file, command) if path.is_file()]
    return [number for status in statuses for number in (status.st_size, status.st_mtime_ns)]


def run_alone(retry: Retry, attempts: int, listed: bool, directory: Path) -> None:
    """Runs a failed test alone until it passes, at most `attempts` times."""
    arguments = ["--exact", retry.test] if retry.test else []
    threads = os.cpu_count() or 1
    retry.attempts = []
    for number in range(attempts):
        log = directory / f"{file_name(retry.label)}.alone-{number + 1}.log"
        # A short test needs a longer look at the load than its own time.
        load = Load()
        time.sleep(0.5)
        outcome = run(retry.program, arguments, log)
        # `--exact` with a name that does not exist passes with no test.
        passed = outcome.ok and (retry.test is None or outcome.passed == 1)
        retry.attempts.append(Attempt(passed, is_busy(load.others(), threads)))
        if passed:
            break
    retry.verdict = verdict(retry.attempts, listed)


def file_name(label: str) -> str:
    return re.sub(r"[^A-Za-z0-9_.-]+", "_", label)[:120]


class Durations:
    """How long each program took last time in this tree, for the order."""

    def __init__(self, path: Path) -> None:
        self.path = path
        try:
            self.seconds: dict[str, float] = json.loads(path.read_text())
        except (OSError, ValueError):
            self.seconds = {}

    def order(self, programs: list[Program]) -> list[Program]:
        """The longest first; a new program first of all."""
        return sorted(programs, key=lambda p: -self.seconds.get(p.label, float("inf")))

    def save(self, outcomes: dict[str, Outcome]) -> None:
        self.seconds |= {label: round(o.seconds, 2) for label, o in outcomes.items()}
        self.path.write_text(json.dumps(self.seconds, indent=1, sort_keys=True))


def run_parallel(
    programs: list[Program], jobs: int, skip: Callable[[Program], list[str]], directory: Path
) -> dict[str, Outcome]:
    done = 0
    lock = threading.Lock()

    def one(program: Program) -> tuple[str, Outcome]:
        nonlocal done
        # With `--exact`, `--skip` takes whole names.
        names = skip(program)
        arguments = (
            ["--exact", *(part for name in names for part in ("--skip", name))] if names else []
        )
        outcome = run(program, arguments, directory / f"{file_name(program.label)}.log")
        with lock:
            done += 1
            if not outcome.ok:
                print(f"  failed in the parallel run: {program.label}", flush=True)
            elif done % 50 == 0:
                print(f"  {done} of {len(programs)} programs", flush=True)
        return program.label, outcome

    with ThreadPoolExecutor(jobs) as pool:
        return dict(pool.map(one, programs))


def failures_of(program: Program, outcome: Outcome) -> list[Retry]:
    if outcome.ok:
        return []
    output = Path(outcome.log).read_text(errors="replace")
    # Another exit code with failed tests: the program also crashed after its result line.
    reliable = outcome.failed and outcome.complete and outcome.code == LIBTEST_FAILED
    tests: list[str | None] = [*outcome.failed] if reliable else [None]
    return [Retry(program, test, message_of(output, test), stamp(program)) for test in tests]


# --- The commands ---------------------------------------------------------


def kept_runs() -> list[Path]:
    """The directories of the runs, the newest last."""
    return sorted(path for path in RUNS.glob("[0-9]*") if path.is_dir())


def new_directory() -> Path:
    RUNS.mkdir(parents=True, exist_ok=True)
    for old in kept_runs()[: -(KEPT_RUNS - 1)]:
        shutil.rmtree(old)
    directory = RUNS / time.strftime("%Y%m%d-%H%M%S")
    directory.mkdir()
    latest = RUNS / "latest"
    latest.unlink(missing_ok=True)
    latest.symlink_to(directory.name)
    return directory


def git(*arguments: str, environ: dict[str, str] | None = None) -> str:
    command = ["git", "-C", str(ROOT), *arguments]
    result = subprocess.run(command, env=environ, stdout=subprocess.PIPE, text=True, check=True)
    return result.stdout.strip()


def tree_of_files() -> str:
    """The git tree of all files that git does not ignore, as they are now. The user's index
    does not change."""
    index = Path(git("rev-parse", "--path-format=absolute", "--git-path", "index"))
    with tempfile.TemporaryDirectory(prefix="swb-index-") as directory:
        copy = Path(directory) / "index"
        shutil.copy2(index, copy)
        environ = os.environ | {"GIT_INDEX_FILE": str(copy)}
        git("add", "--all", environ=environ)
        return git("write-tree", environ=environ)


def changed_files(before: str, after: str) -> list[str]:
    """The files that differ, without docs."""
    names = git("diff", "--name-only", before, after).splitlines()
    return [name for name in names if not name.startswith("docs/") and not name.endswith(".md")]


@dataclass
class Result:
    """What `result.json` holds; it is written when the run is complete."""

    tree: str
    """The files that the run tested (`tree_of_files`)."""
    doc_code: int
    """The exit code of the doc tests."""
    retries: list[Retry]


def write_result(directory: Path, result: Result) -> None:
    (directory / "result.json").write_text(json.dumps(asdict(result), indent=1))


def read_result(directory: Path) -> Result:
    data = json.loads((directory / "result.json").read_text())
    retries = [
        Retry(
            Program(**entry["program"]),
            entry["test"],
            entry["message"],
            entry["stamp"],
            [Attempt(**attempt) for attempt in entry["attempts"]],
            Verdict(entry["verdict"]),
        )
        for entry in data["retries"]
    ]
    return Result(data["tree"], data["doc_code"], retries)


def report(retries: list[Retry], doc_failed: list[Path]) -> int:
    """Prints the verdicts and the runs whose doc tests failed, and returns the exit code."""
    for kind in Verdict:
        for retry in retries:
            if retry.verdict is not kind:
                continue
            passed = sum(attempt.passed for attempt in retry.attempts)
            busy = ", the machine was busy" if any(a.busy for a in retry.attempts) else ""
            print(f"{kind}: {retry.label} ({passed} of {len(retry.attempts)} alone{busy})")
            if kind is not Verdict.LISTED:
                print(f"    {retry.message}")
    kinds = {retry.verdict for retry in retries}
    if Verdict.NOT_LISTED in kinds:
        print(
            "NOT LISTED: read the message. A time limit under load: add the test to"
            " tools/load_sensitive.toml. A wrong value is a real failure until explained."
        )
    if Verdict.UNDECIDED in kinds:
        print("UNDECIDED: `just retry-undecided` repeats these when the machine is quiet.")
    for directory in doc_failed:
        print(f"REAL FAILURE: the doc tests failed, see {directory / 'doc-tests.log'}")
    if doc_failed or kinds & {Verdict.FAILED, Verdict.NOT_LISTED}:
        return EXIT_FAILED
    return EXIT_UNDECIDED if Verdict.UNDECIDED in kinds else 0


def note_flakes(retries: list[Retry]) -> None:
    """One line for each test that failed only under load, in
    `tmp/test-run/passed-alone.log`."""
    load = os.getloadavg()[0]
    with (RUNS / "passed-alone.log").open("a") as log:
        for retry in retries:
            if retry.verdict in (Verdict.LISTED, Verdict.NOT_LISTED):
                when = time.strftime("%Y-%m-%d %H:%M")
                log.write(f"{when} load {load:.0f} {retry.label}: {retry.message}\n")


def minutes(seconds: float) -> str:
    return f"{int(seconds) // 60} min {int(seconds) % 60} s"


def run_tests(cargo_args: list[str], crates: list[str], jobs: int, doc: bool) -> int:
    start = time.monotonic()
    tree = tree_of_files()
    if crates:
        selection = [*crate_arguments(workspace_metadata(cargo_args), crates), *cargo_args]
        cargo_args = ["--workspace", *cargo_args]
    else:
        selection = [*cargo_args, "--tests"]
    directory = new_directory()
    print(f"building; the output of each program goes to {directory}", flush=True)
    programs = record(selection)
    if isinstance(programs, int):
        print(f"REAL FAILURE: the build failed (exit {programs})")
        return EXIT_FAILED
    if crates:
        programs = [program for program in programs if program.crate in crates]
    if not programs:
        print("REAL FAILURE: cargo started no test program")
        return EXIT_FAILED
    labels = [program.label for program in programs]
    if len(set(labels)) != len(labels):
        raise RuntimeError("two test programs with one name")
    built = time.monotonic()
    listed = load_list(LOAD_SENSITIVE)

    def alone(program: Program) -> list[str]:
        return [entry.test for entry in listed if entry.alone and entry.program == program.label]

    durations = Durations(RUNS / "durations.json")
    print(
        f"built in {minutes(built - start)}; {len(programs)} programs, {jobs} at a time", flush=True
    )
    outcomes = run_parallel(durations.order(programs), jobs, alone, directory)
    durations.save(outcomes)
    retries: list[Retry] = []
    extra = 0
    for program in programs:
        retries += failures_of(program, outcomes[program.label])
        for test in alone(program):
            log = directory / f"{file_name(f'{program.label} {test}')}.log"
            outcome = run(program, ["--exact", test], log)
            extra += outcome.passed
            if outcome.ok and outcome.passed != 1:
                raise RuntimeError(f"tools/load_sensitive.toml: no test {test} in {program.label}")
            retries += failures_of(program, outcome)
    parallel = time.monotonic()
    attempts = ATTEMPTS if len(retries) <= MANY_FAILURES else 1
    for retry in retries:
        run_alone(retry, attempts, is_listed(listed, retry.program, retry.test), directory)
    note_flakes(retries)
    doc_code = 0
    if doc:
        command = ["cargo", "test", "--locked", "--no-fail-fast", "--doc", *cargo_args]
        with (directory / "doc-tests.log").open("wb") as log:
            doc_code = subprocess.run(command, cwd=ROOT, stdout=log, stderr=log).returncode
    write_result(directory, Result(tree, doc_code, retries))
    end = time.monotonic()
    print()
    code = report(retries, [directory] if doc_code else [])
    tests = sum(outcome.passed + len(outcome.failed) for outcome in outcomes.values()) + extra
    ignored = sum(outcome.ignored for outcome in outcomes.values())
    state = {0: "PASSED", EXIT_FAILED: "FAILED", EXIT_UNDECIDED: "UNDECIDED"}[code]
    print(
        f"{state}: {len(programs)} programs, {tests} tests, {ignored} ignored; build"
        f" {minutes(built - start)}, tests {minutes(parallel - built)},"
        f" failed tests again and doc tests {minutes(end - parallel)}"
    )
    return code


def wait_until_quiet() -> bool:
    """Waits until the other programs leave `FREE_THREADS` free for `QUIET_S`;
    False after `GIVE_UP_S`."""
    threads = os.cpu_count() or 1
    begin = quiet_since = time.monotonic()
    while time.monotonic() - begin < GIVE_UP_S:
        load = Load()
        time.sleep(5)
        if is_busy(load.others(), threads):
            quiet_since = time.monotonic()
        elif time.monotonic() - quiet_since >= QUIET_S:
            return True
    return False


def runs_of_these_files() -> dict[Path, Result]:
    """The complete runs whose files are those of now (docs may differ)."""
    tree = tree_of_files()
    found = {}
    for directory in kept_runs():
        if not (directory / "result.json").exists():
            print(f"not used: {directory.name} did not end")
        elif changed := changed_files((result := read_result(directory)).tree, tree):
            print(f"not used: {directory.name}, files changed since: {', '.join(changed[:5])}")
        else:
            found[directory] = result
    return found


def retry_undecided() -> int:
    results = runs_of_these_files()
    if not results:
        print("no complete test run of these files: run the tests again", file=sys.stderr)
        return 2
    retries = [retry for result in results.values() for retry in result.retries]
    doc_failed = [directory for directory, result in results.items() if result.doc_code]
    undecided = [retry for retry in retries if retry.verdict is Verdict.UNDECIDED]
    if not undecided:
        print("no undecided test")
        return report(retries, doc_failed)
    if changed := [r.program.label for r in undecided if stamp(r.program) != r.stamp]:
        print(f"built again since the test run, run the tests again: {', '.join(changed)}")
        return EXIT_FAILED
    print(
        f"{len(undecided)} undecided; waiting until the machine is quiet for {QUIET_S:.0f} s",
        flush=True,
    )
    if not wait_until_quiet():
        print(f"UNDECIDED: the machine was not quiet for {minutes(GIVE_UP_S)}; tell the owner")
        return EXIT_UNDECIDED
    listed = load_list(LOAD_SENSITIVE)
    for directory, result in results.items():
        for retry in result.retries:
            if retry.verdict is Verdict.UNDECIDED:
                run_alone(retry, ATTEMPTS, is_listed(listed, retry.program, retry.test), directory)
        write_result(directory, result)
    note_flakes(undecided)
    return report(retries, doc_failed)


def run_library(crate: str, features: list[str], arguments: list[str]) -> int:
    """`just t-lib`: the unit tests of one crate, from the build that all commands share."""
    programs = record(["--workspace", "--lib", *features])
    if isinstance(programs, int):
        return programs
    found = [program for program in programs if program.crate == crate]
    if not found:
        print(f"no crate {crate} with a library", file=sys.stderr)
        return 2
    command = [str(ROOT / ".cargo" / "run-capped"), *found[0].argv, *arguments]
    return subprocess.run(command, cwd=found[0].cwd, env=found[0].environ).returncode


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(prog="test_run")
    commands = parser.add_subparsers(dest="command", required=True)
    run_parser = commands.add_parser(
        "run", help="build and run tests; cargo's arguments after `--`"
    )
    run_parser.add_argument("--crate", action="append", default=[], help="only this crate (repeat)")
    run_parser.add_argument("--jobs", type=int, default=JOBS)
    run_parser.add_argument("--no-doc", action="store_true", help="without the doc tests")
    commands.add_parser("retry-undecided")
    library = commands.add_parser("lib", help="the unit tests of one crate")
    library.add_argument("--features", action="append", default=[])
    library.add_argument("crate")
    library.add_argument("arguments", nargs=argparse.REMAINDER, help="of the test program")
    own, _, cargo_args = (argv, None, []) if "--" not in argv else split_at(argv, "--")
    args = parser.parse_args(own)
    if args.command == "retry-undecided":
        return retry_undecided()
    if args.command == "lib":
        features = [part for name in args.features for part in ("--features", name)]
        return run_library(crate_name(args.crate), features, args.arguments)
    crates = [crate_name(text) for text in args.crate]
    return run_tests(cargo_args, crates, args.jobs, not args.no_doc)


def split_at(argv: list[str], mark: str) -> tuple[list[str], str, list[str]]:
    index = argv.index(mark)
    return argv[:index], mark, argv[index + 1 :]


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
