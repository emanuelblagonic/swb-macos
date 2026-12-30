"""`just job`, `just wait`, `just jobs`, `just stop-job`: long commands of an
agent, without `sleep` (ADR 0078).

`just job NAME COMMAND...` starts the command at the lowest priority
(`tools/low`), with its output in `tmp/jobs/NAME.log`, and waits up to
`WAIT_S` for its end. `just wait NAME` goes on waiting. Both return at the
moment the job ends, with its exit code, the lines of its log that name a
failure, and the end of the log; or, when it still runs, with the exit code
`RUNNING`. Claude Code moves a command of a sub-agent to the background
after 120 s, so the wait is a bit shorter.

Only the standard library, so that a call takes no time.
"""

import argparse
import json
import os
import re
import signal
import subprocess
import sys
import time
from dataclasses import asdict, dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

WAIT_S = 110.0
"""How long one call waits."""

RUNNING = 75
"""The exit code of a call that ends before the job (EX_TEMPFAIL): not 0, so
that a chain with `&&` does not go on."""

LOST = 70
"""The exit code of a job that ended without a code (its shell was killed)."""

NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]{0,60}")

FAILURE = re.compile(
    r"^test .* \.\.\. FAILED$"
    r"|^(error|FAILED|ERROR)\b"
    r"|^test result: FAILED"
    r"|panicked at "
    r"|^(REAL FAILURE|NOT LISTED|UNDECIDED)\b"
)
"""The lines of a log that name a failure: cargo, libtest, pytest and
`swbtools.test_run`."""

MAX_FAILURES = 20
TAIL_LINES = 12
MAX_LINE = 300
LOG_READ_LIMIT = 32 << 20

SUPERVISOR = """exit_file=$1
shift
"$@"
echo "$? $(date +%s)" >"$exit_file.new"
mv "$exit_file.new" "$exit_file"
"""
"""Runs the command and writes its exit code and end time, in one step."""


@dataclass
class Job:
    """What `NAME.json` holds."""

    name: str
    command: list[str]
    pid: int
    start_ticks: int
    """The start time of the process, so that a pid used again is noticed."""
    started: float


class JobError(Exception):
    """A wrong use; the message goes to the user."""


def start_ticks(pid: int) -> int | None:
    """The start time of a process that is alive (field 22 of its `stat`)."""
    try:
        stat = Path(f"/proc/{pid}/stat").read_text()
    except OSError:
        return None
    fields = stat.rpartition(")")[2].split()
    return None if fields[0] == "Z" else int(fields[19])


class Jobs:
    """The jobs of one tree."""

    def __init__(self, directory: Path, prefix: list[str]) -> None:
        self.directory = directory
        self.prefix = prefix

    def path(self, name: str, suffix: str) -> Path:
        if not NAME.fullmatch(name):
            raise JobError(f"bad job name {name!r}: letters, digits, `.`, `_` and `-`")
        return self.directory / f"{name}.{suffix}"

    def load(self, name: str) -> Job:
        try:
            return Job(**json.loads(self.path(name, "json").read_text()))
        except FileNotFoundError:
            raise JobError(f"no job {name!r} (`just jobs` lists them)") from None

    def ended(self, job: Job) -> tuple[int, float] | None:
        """The exit code and the end time, or None while the job runs."""
        exit_file = self.path(job.name, "exit")
        alive = start_ticks(job.pid) == job.start_ticks
        # Read after the check of the process: it writes the file at its end.
        try:
            code, when = exit_file.read_text().split()
        except FileNotFoundError:
            return None if alive else (LOST, time.time())
        return int(code), float(when)

    def start(self, name: str, command: list[str]) -> Job:
        """Starts `command`; one argument with a space is a shell command."""
        if not command:
            raise JobError("usage: just job NAME COMMAND...")
        state = self.path(name, "json")
        if state.exists() and self.ended(self.load(name)) is None:
            raise JobError(
                f"the job {name!r} still runs: `just wait {name}` or `just stop-job {name}`"
            )
        self.directory.mkdir(parents=True, exist_ok=True)
        exit_file = self.path(name, "exit")
        exit_file.unlink(missing_ok=True)
        run = ["bash", "-c", command[0]] if len(command) == 1 and " " in command[0] else command
        with self.path(name, "log").open("wb") as log:
            process = subprocess.Popen(
                ["bash", "-c", SUPERVISOR, "job", str(exit_file), *self.prefix, *run],
                stdin=subprocess.DEVNULL,
                stdout=log,
                stderr=subprocess.STDOUT,
                start_new_session=True,
            )
        job = Job(name, command, process.pid, start_ticks(process.pid) or 0, time.time())
        state.write_text(json.dumps(asdict(job)))
        return job

    def wait(self, name: str, limit_s: float) -> int:
        """Waits for the end of the job, prints its report and returns the exit
        code of the call."""
        job = self.load(name)
        deadline = time.monotonic() + limit_s
        while (end := self.ended(job)) is None:
            if time.monotonic() >= deadline:
                since = time.time() - job.started
                last = last_line(self.path(name, "log"))
                print(f"RUNNING: {name}, for {since:.0f} s; last line: {last}")
                print(f"Call `just wait {name}` again; it returns when the job ends.")
                return RUNNING
            reap(job.pid)
            time.sleep(0.1)
        code, when = end
        log = self.path(name, "log")
        result = "ended without an exit code (killed)" if code == LOST else f"exit {code}"
        print(f"{name}: {result} after {max(0.0, when - job.started):.0f} s; log: {log}")
        failures, tail = summary(log)
        for line in failures:
            print(f"  {line}")
        if failures:
            print("--- end of the log")
        for line in tail:
            print(line)
        return code

    def stop(self, name: str) -> None:
        job = self.load(name)
        if self.ended(job) is not None:
            raise JobError(f"the job {name!r} has ended")
        os.killpg(job.pid, signal.SIGTERM)
        deadline = time.monotonic() + 5
        while start_ticks(job.pid) == job.start_ticks and time.monotonic() < deadline:
            reap(job.pid)
            time.sleep(0.05)
        if start_ticks(job.pid) == job.start_ticks:
            os.killpg(job.pid, signal.SIGKILL)
        print(f"{name}: stopped")

    def list(self) -> None:
        for state in sorted(self.directory.glob("*.json"), key=lambda p: p.stat().st_mtime):
            job = self.load(state.stem)
            end = self.ended(job)
            result = "RUNNING" if end is None else f"exit {end[0]}"
            print(f"{job.name:20} {result:9} {' '.join(job.command)[:100]}")


def reap(pid: int) -> None:
    """Collects the job's process if this call started it: a dead child that
    nobody waits for still has its `stat`."""
    try:
        os.waitpid(pid, os.WNOHANG)
    except ChildProcessError:
        return


def read_log(log: Path) -> list[str]:
    with log.open("rb") as file:
        size = file.seek(0, os.SEEK_END)
        file.seek(max(0, size - LOG_READ_LIMIT))
        return [line[:MAX_LINE] for line in file.read().decode(errors="replace").splitlines()]


def last_line(log: Path) -> str:
    return next((line for line in reversed(read_log(log)) if line.strip()), "(none)")


def summary(log: Path) -> tuple[list[str], list[str]]:
    """The first lines that name a failure, and the end of the log."""
    lines = read_log(log)
    tail = lines[-TAIL_LINES:]
    failures = [line for line in lines[:-TAIL_LINES] if FAILURE.search(line)]
    if len(failures) > MAX_FAILURES:
        more = len(failures) - MAX_FAILURES
        failures = [*failures[:MAX_FAILURES], f"... and {more} more"]
    return failures, tail


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(prog="just")
    commands = parser.add_subparsers(dest="command", required=True)
    job = commands.add_parser("job")
    job.add_argument("name")
    job.add_argument("words", nargs=argparse.REMAINDER)
    for command in ("wait", "stop-job"):
        commands.add_parser(command).add_argument("name")
    commands.add_parser("jobs")
    args = parser.parse_args(argv)
    jobs = Jobs(ROOT / "tmp" / "jobs", [str(ROOT / "tools" / "low")])
    try:
        match args.command:
            case "job":
                jobs.start(args.name, args.words)
                return jobs.wait(args.name, WAIT_S)
            case "wait":
                return jobs.wait(args.name, WAIT_S)
            case "stop-job":
                jobs.stop(args.name)
            case "jobs":
                jobs.list()
    except JobError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
