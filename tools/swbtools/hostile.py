"""`swbtools hostile`: runs swb on the hostile-page set and checks limits.

Each case (`hostile_cases/`) is a page that goes just past a documented
limit of swb. The runner loads it with the release binary, `JOBS` cases at a
time, and measures the wall time and the peak resident memory. A case
passes when swb finishes within the time and memory limits of the case
without a panic. A case that failed beside others in a way that the load
can cause (`LOAD_OUTCOMES`) runs again alone after them, and that run counts. A
watchdog kills swb when it exceeds twice the time limit
or the memory cap, so that a bug cannot take the machine down.

Known failures (open bugs) must fail; a known failure that passes is an
error, so that the list stays current. See docs/testing.md.
"""

import contextlib
import logging
import math
import os
import shutil
import signal
import socketserver
import subprocess
import threading
import time
from collections.abc import Callable, Iterator
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path

from swbtools import hostile_live, leftovers, paths, swb, webgl
from swbtools.hostile_cases import CASES, Case
from swbtools.hostile_cases.event_streams import serve_event_stream
from swbtools.hostile_cases.referrer import serve_refresh
from swbtools.hostile_cases.sockets import serve_socket
from swbtools.procfs import status_kib
from swbtools.reference import scaled_viewport
from swbtools.test_run import Load, is_busy

log = logging.getLogger(__name__)

VIEWPORT = (1280, 800)
"""The viewport of all cases, in CSS px."""

MIN_ZOOM, MAX_ZOOM = 0.25, 5.0
"""The page zoom limits of the engine (`MIN_ZOOM`, `MAX_ZOOM` of `page/zoom.rs`);
`--zoom` takes values between them."""

JOBS = 4
"""Cases at a time. The times of a run with more than 1 are not measurements."""

KILL_FACTOR = 2.0
"""The watchdog kills swb after this many times the time limit."""

MAX_TIME_LIMIT_S = 40.0
"""The highest time limit of a case: the budget of a document's long tasks is 30 s (ADR 0028
section 16)."""

MAX_RSS_LIMIT_MIB = 2048
"""The highest memory limit of a case without media and WebGL."""

MAX_RSS_CAP_MIB = 4096
"""The memory cap is twice the case's limit, but never above this."""

POLL_S = 0.05
"""Interval of the watchdog's memory sampling."""

MIN_SAMPLE_KIB = 16 << 10
"""Samples below this are from the moment of `exec` and are not used."""

LOG_READ_LIMIT = 8 << 20
"""At most this many bytes of swb's log are read back."""

OK, SLOW, MEMORY, PANIC, ERROR, INACTIVE = "ok", "slow", "memory", "panic", "error", "inactive"
LOAD_OUTCOMES = (SLOW, MEMORY, INACTIVE)
"""What the other cases of a run can cause: past a limit of the case, or stopped by the time
limit of a script before the limit that the case is for. A panic or an error counts at once."""
BUSY_NOTE = " (other programs kept the machine busy: run it again)"
KNOWN = "known failure"
UNEXPECTED_PASS = "unexpected pass"
PASSES_AT_ZOOM = "passes (known failure at 100 %)"
SKIPPED = "skipped"


def _version(binary: Path) -> str:
    """The text of `binary --version` ("" if it does not run)."""
    try:
        result = subprocess.run(
            [str(binary), "--version"], capture_output=True, text=True, timeout=30, check=False
        )
    except (OSError, subprocess.TimeoutExpired):
        return ""
    return result.stdout


def has_media(binary: Path) -> bool:
    """Whether `binary` is a build with the Cargo feature `media` (its
    `--version` names FFmpeg)."""
    return "FFmpeg" in _version(binary)


def has_webgl(binary: Path) -> bool:
    """Whether `binary` is a build with the Cargo feature `webgl` (its
    `--version` says `webgl: in this build`)."""
    return "webgl: in this build" in _version(binary)


_warned_children = False
"""Whether the missing `children` files were reported (once per run)."""


def children(pid: int) -> list[int]:
    """The child processes of `pid` (its GPU process), from
    `/proc/PID/task/*/children`. Without those files (a kernel without
    `CONFIG_PROC_CHILDREN`) the list is empty and the GPU process's memory is
    not counted: a warning says so once."""
    global _warned_children
    found: list[int] = []
    paths = list(Path(f"/proc/{pid}/task").glob("*/children"))
    if not paths and not _warned_children and Path(f"/proc/{pid}/task").is_dir():
        _warned_children = True
        log.warning(
            "/proc/%d/task/*/children is missing (no CONFIG_PROC_CHILDREN): "
            "the memory of the GPU process is not counted",
            pid,
        )
    for path in paths:
        with contextlib.suppress(OSError, ValueError):
            found.extend(int(word) for word in path.read_text(encoding="utf-8").split())
    return found


@dataclass(frozen=True)
class RunResult:
    """What one run of swb did."""

    returncode: int
    """Exit status; `-N` if signal N ended the process."""
    wall_s: float
    peak_mib: float
    killed: str | None
    """`time` or `memory` if the watchdog killed the process."""
    log: str
    """swb's stdout and stderr."""


def classify(case: Case, run: RunResult) -> str:
    """Returns the outcome of a run, without regard to known failures:
    `ok`, `slow`, `memory`, `panic`, `error` (also: swb logged the warning
    that `forbid_log` names) or `inactive` (swb did not log the warning that
    shows the limit acted)."""
    if "panicked" in run.log or (run.returncode == 101 and run.killed is None):
        return PANIC
    if run.killed == "memory" or run.peak_mib > case.rss_limit_mib:
        return MEMORY
    if run.killed == "time" or run.wall_s > case.time_limit_s:
        return SLOW
    if run.returncode != 0:
        return ERROR
    if case.forbid_log is not None and case.forbid_log in run.log:
        return ERROR
    expected = (case.expect_log,) if isinstance(case.expect_log, str) else case.expect_log
    if expected is not None and any(text not in run.log for text in expected):
        return INACTIVE
    return OK


def can_be_load(case: Case, run: RunResult) -> bool:
    """Whether the cases beside this one can have caused its failure. A run with a bad exit
    status or a forbidden warning also failed in another way."""
    crashed = run.returncode != 0 and run.killed is None
    forbidden = case.forbid_log is not None and case.forbid_log in run.log
    return classify(case, run) in LOAD_OUTCOMES and not crashed and not forbidden


def limit_problem(case: Case) -> str | None:
    """What is wrong with the description or the limits of a case. `hostile` asks before it
    runs anything, so that the author of a new case knows at once."""
    # A media build may hold up to the runner's cap (the frame budget of the pipelines is
    # 2 GiB, M14 feature 10a); so may a WebGL case, whose GPU process counts too (its data
    # limit is 3 GiB, M23 step 5a4b).
    most = MAX_RSS_CAP_MIB if case.media_only or case.webgl else MAX_RSS_LIMIT_MIB
    if not case.description.strip():
        return "the case has no description"
    if not 0 < case.time_limit_s <= MAX_TIME_LIMIT_S:
        return f"time_limit_s is {case.time_limit_s:g}, the maximum is {MAX_TIME_LIMIT_S:g}"
    if not 0 < case.rss_limit_mib <= most:
        return f"rss_limit_mib is {case.rss_limit_mib}, the maximum is {most}"
    if case.known_failure is not None and not case.known_failure.strip():
        return "known_failure has no text"
    return None


def verdict(case: Case, outcome: str, zoom: float = 1.0) -> tuple[str, bool]:
    """Returns the result to print and whether it counts as a pass. A known
    failure passes when it fails, and fails when it passes. The known failures are
    those of 100 %: at another `zoom` a case that passes is a line
    (`PASSES_AT_ZOOM`), not a failure of the run."""
    if case.known_failure is None:
        return outcome, outcome == OK
    if outcome == OK:
        if zoom != 1:
            return PASSES_AT_ZOOM, True
        return UNEXPECTED_PASS, False
    return KNOWN, True


def _kill(pid: int) -> None:
    """Kills the process group of `pid` (started with a new session)."""
    with contextlib.suppress(ProcessLookupError, PermissionError):
        os.killpg(pid, signal.SIGKILL)


def run_limited(
    command: list[str],
    log_file: Path,
    max_wall_s: float,
    max_rss_mib: float,
    poll_s: float = POLL_S,
    extra_env: dict[str, str] | None = None,
) -> RunResult:
    """Runs `command` and returns its exit status, wall time and peak
    memory. Output goes to `log_file`. The watchdog kills the process when
    it runs longer than `max_wall_s` or its resident memory exceeds
    `max_rss_mib`. The peak is the high-water mark of the resident memory.
    `ru_maxrss` of the child includes the memory of this process at the
    time of the `fork` (and so is too high for small runs): it is used only
    when it is above that, and then it is exact. Otherwise the peak is the
    watchdog's last sample of the kernel's high-water mark (for runs of a
    few poll intervals, that can be low); with no useful sample it is
    `ru_maxrss`. The child processes of swb (the GPU process of a WebGL
    build, M23 step 5a4b) count too: each sample adds their resident
    memory to swb's high-water mark (not their high-water marks: a killed
    GPU process that is still exiting keeps its mark while its successor
    grows); `ru_maxrss` is then the largest of swb and its children, and the
    peak is the larger of it and the samples. `extra_env` is added to the
    environment."""
    log_file.parent.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ)
    env.setdefault("RUST_LOG", "warn")
    env.update(extra_env or {})
    start = time.monotonic()
    killed = None
    # A SIGTERM or SIGKILL of this tool skips the `except` below.
    leftovers.guard()
    sampled_kib = 0
    with log_file.open("wb") as output:
        process = subprocess.Popen(
            command,
            env=env,
            stdout=output,
            stderr=subprocess.STDOUT,
            stdin=subprocess.DEVNULL,
            start_new_session=True,
        )
        pid = process.pid
        parent_kib = status_kib(os.getpid(), "VmHWM")
        try:
            while True:
                done, status, usage = os.wait4(pid, os.WNOHANG)
                if done:
                    break
                own = status_kib(pid, "VmHWM")
                tree = own + sum(status_kib(child, "VmRSS") for child in children(pid))
                sampled_kib = max(sampled_kib, tree)
                if killed is None:
                    if sampled_kib / 1024 > max_rss_mib:
                        killed = "memory"
                    elif time.monotonic() - start > max_wall_s:
                        killed = "time"
                    if killed is not None:
                        _kill(pid)
                time.sleep(poll_s)
        except BaseException:
            # Ctrl+C: swb is in its own session and does not get the signal.
            _kill(pid)
            with contextlib.suppress(ChildProcessError):
                os.waitpid(pid, 0)
            process.returncode = -signal.SIGKILL
            raise
        wall = time.monotonic() - start
        _kill(pid)  # children that outlive swb
        process.returncode = 0  # reaped above; keeps Popen from waiting again
    code = os.waitstatus_to_exitcode(status)
    if usage.ru_maxrss > parent_kib or sampled_kib < MIN_SAMPLE_KIB:
        # `ru_maxrss` covers the children too, as the largest of them.
        peak_kib = max(usage.ru_maxrss, sampled_kib)
    else:
        peak_kib = sampled_kib
    text = _read_log(log_file)
    return RunResult(code, wall, peak_kib / 1024, killed, text)


def _read_log(log_file: Path) -> str:
    """The head of the log, at most `LOG_READ_LIMIT` bytes."""
    with log_file.open("rb") as handle:
        return handle.read(LOG_READ_LIMIT).decode("utf-8", errors="replace")


class StallServer:
    """A local HTTP server for the cases that need a peer that does not
    answer (feature 10a, `Case.server`): in mode `never` it reads the
    request and then holds the connection open; in mode `slow` it answers
    `ok` (with `Access-Control-Allow-Origin: *`) after `SLOW_S` seconds. It
    runs on daemon threads until `close`. In mode `big` it answers every
    request with a body of `BIG_MIB` MiB. In mode `mixed` (M22 step 3.5) the
    path decides: `/never...` as `never`, `/huge...` a script of `HUGE_MIB`
    MiB, `/endless...` a body without an end (M22 step 6), any other path a
    short script at once. In mode `refresh` (M25 step 1) the path decides, see
    `serve_refresh`. In mode `sockets` (M27 step 2) the path decides, see `serve_socket`: WebSocket
    handshakes that never answer, sockets that stay open, flood or close at once. In mode
    `event_streams` (M27 step 3) see `serve_event_stream`: streams that hold, end at once, send
    one long `id` and short events, or one endless line. The page finds its port in the text
    `__PORT__`.

    The media modes (M14 feature 10a) serve the file of the request's path
    from the case's directory: `endless` answers 200 without a length, sends
    the file and holds the connection open; `endless-skip` sends the file and
    then 64 KiB MP4 `free` boxes (which a demuxer skips) for `HOLD_S`;
    `lie-range` and `lie-total` answer `Range` requests with 206, and from the
    second answer on with a `Content-Range` that starts one byte late, or with
    a total that grows by one at each answer; each answer closes after
    `LIE_CHUNK` bytes of its body, so that a client asks again. The modes of
    `hostile_live.MODES` (`live-fast`, `live-head-only`, `live-garbage`,
    `live-many`, `live-huge-rate`, `live-pts-jump`, `live-reset-end`; M16 step
    3b1) are live audio stations that misbehave."""

    SLOW_S = 2.0
    BIG_MIB = 60
    HUGE_MIB = 300
    HOLD_S = 120.0
    LIE_CHUNK = 64 << 10

    def __init__(self, mode: str, directory: Path | None = None) -> None:
        server = self
        self.answers = 0
        lock = threading.Lock()

        def serve_media(handler: socketserver.StreamRequestHandler, request: list[str]) -> None:
            path = request[0].split(" ")[1].split("?")[0].lstrip("/") if request else ""
            file = (directory or Path()) / path
            data = file.read_bytes() if path and file.is_file() else b""
            if mode in ("endless", "endless-skip"):
                head = "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nConnection: close\r\n\r\n"
                handler.wfile.write(head.encode() + data)
                handler.wfile.flush()
                deadline = time.monotonic() + server.HOLD_S
                box = (1 << 16).to_bytes(4, "big") + b"free" + bytes((1 << 16) - 8)
                while time.monotonic() < deadline:
                    if mode == "endless":
                        time.sleep(1.0)
                    else:
                        handler.wfile.write(box)
                return
            with lock:
                earlier = server.answers
                server.answers += 1
            ranges = [line for line in request if line.lower().startswith("range:")]
            first, _, last = (ranges[0].split("=", 1)[1].strip() if ranges else "0-").partition("-")
            start = int(first or 0)
            end = min(int(last), len(data) - 1) if last else len(data) - 1
            shown_start = start + int(mode == "lie-range" and earlier > 0)
            shown_total = len(data) + (earlier if mode == "lie-total" else 0)
            body = data[start : end + 1]
            head = (
                "HTTP/1.1 206 Partial Content\r\nContent-Type: video/mp4\r\n"
                "Accept-Ranges: bytes\r\n"
                f"Content-Range: bytes {shown_start}-{end}/{shown_total}\r\n"
                f"Content-Length: {len(body)}\r\nConnection: close\r\n\r\n"
            )
            # Each answer closes after `LIE_CHUNK` bytes of its body, so that
            # the client asks again (and meets the lie) even for a small file.
            handler.wfile.write(head.encode() + body[: server.LIE_CHUNK])

        class Handler(socketserver.StreamRequestHandler):
            def handle(self) -> None:
                try:
                    request = []
                    while line := self.rfile.readline().strip():
                        request.append(line.decode("latin-1"))
                    if mode in ("endless", "endless-skip", "lie-range", "lie-total"):
                        serve_media(self, request)
                    elif mode in hostile_live.MODES:
                        hostile_live.serve(self, request, mode, directory or Path())
                    elif mode == "refresh":
                        serve_refresh(self, request)
                    elif mode == "sockets":
                        serve_socket(self, request)
                    elif mode == "event_streams":
                        serve_event_stream(self, request)
                    elif mode == "mixed":
                        path = request[0].split(" ")[1] if request else ""
                        if path.startswith("/never"):
                            time.sleep(3600)
                        if path.startswith("/endless"):
                            # M22 step 6: a body without an end, as fast as the
                            # client takes it, for `HOLD_S`.
                            head = (
                                "HTTP/1.1 200 OK\r\nAccess-Control-Allow-Origin: *\r\n"
                                "Content-Type: application/octet-stream\r\n"
                                "Connection: close\r\n\r\n"
                            )
                            self.wfile.write(head.encode())
                            chunk = b"x" * (64 << 10)
                            deadline = time.monotonic() + server.HOLD_S
                            while time.monotonic() < deadline:
                                self.wfile.write(chunk)
                            return
                        size = server.HUGE_MIB << 20 if path.startswith("/huge") else 2
                        head = (
                            "HTTP/1.1 200 OK\r\nAccess-Control-Allow-Origin: *\r\n"
                            "Content-Type: text/javascript\r\n"
                            f"Content-Length: {size}\r\nConnection: close\r\n\r\n"
                        )
                        self.wfile.write(head.encode() + b"0;")
                        for _ in range((size - 2) >> 10):
                            self.wfile.write(b" " * 1024)
                    elif mode == "big":
                        size = server.BIG_MIB << 20
                        head = (
                            "HTTP/1.1 200 OK\r\nAccess-Control-Allow-Origin: *\r\n"
                            "Content-Type: application/octet-stream\r\n"
                            f"Content-Length: {size}\r\nConnection: close\r\n\r\n"
                        )
                        self.wfile.write(head.encode())
                        chunk = bytes(1 << 20)
                        for _ in range(server.BIG_MIB):
                            self.wfile.write(chunk)
                    elif mode == "slow":
                        time.sleep(server.SLOW_S)
                        body = b"ok"
                        head = (
                            "HTTP/1.1 200 OK\r\nAccess-Control-Allow-Origin: *\r\n"
                            f"Content-Length: {len(body)}\r\nConnection: close\r\n\r\n"
                        )
                        self.wfile.write(head.encode() + body)
                    else:
                        time.sleep(3600)
                except OSError:
                    pass

        class Server(socketserver.ThreadingMixIn, socketserver.TCPServer):
            daemon_threads = True
            allow_reuse_address = True
            request_queue_size = 128

        self._tcp = Server(("127.0.0.1", 0), Handler)
        threading.Thread(target=self._tcp.serve_forever, daemon=True).start()

    @property
    def port(self) -> int:
        """The port that the server listens on."""
        return int(self._tcp.server_address[1])

    def close(self) -> None:
        self._tcp.shutdown()
        self._tcp.server_close()


def write_case(case: Case, directory: Path, port: int = 0) -> Path:
    """Writes the page of `case` and its extra files into `directory` and
    returns the path of the HTML file. `__PORT__` in the texts is replaced
    by `port` (the port of the case's `StallServer`)."""
    shutil.rmtree(directory, ignore_errors=True)
    directory.mkdir(parents=True)
    page = case.build()
    for name, content in page.files.items():
        if isinstance(content, str):
            content = content.replace("__PORT__", str(port))
        data = content.encode() if isinstance(content, str) else content
        (directory / name).parent.mkdir(parents=True, exist_ok=True)
        (directory / name).write_bytes(data)
    index = directory / "index.html"
    index.write_text(page.html.replace("__PORT__", str(port)), encoding="utf-8")
    return index


def valid_zoom(zoom: object) -> bool:
    """True if `zoom` is a number from `MIN_ZOOM` to `MAX_ZOOM` (a bool and NaN are not)."""
    return swb.valid_in_range(zoom, MIN_ZOOM, MAX_ZOOM)


def zoom_root(zoom: float) -> Path:
    """The directory of the runs at page zoom `zoom`: `out/hostile` at 1 (the run of
    today), else `out/hostile-zoom-Z`, so that the runs do not mix."""
    name = "hostile" if zoom == 1 else f"hostile-zoom-{zoom:g}"
    return paths.repo_root() / "out" / name


def sets_own_size(case: Case) -> bool:
    """Whether the swb arguments of `case` have their own `--size` or `--scale`. Such a
    case is skipped at a zoom other than 1: its own window or scale would mix with the
    zoom's."""
    own = ("--size", "--scale")
    return any(
        arg in own or arg.startswith(tuple(f"{name}=" for name in own)) for arg in case.swb_args
    )


def run_case(
    case: Case, binary: Path, root: Path, with_webgl: bool = False, zoom: float = 1.0
) -> RunResult:
    """Writes and runs one case in `root/NAME/` (`with_webgl`: `binary` is a
    WebGL build, see `case_environment`; `zoom`: the window is `VIEWPORT` in device px
    at that page zoom)."""
    stall = StallServer(case.server, root / case.name) if case.server else None
    try:
        env = case_environment(case, with_webgl)
        return _run_case(case, binary, root, stall.port if stall else 0, env, zoom)
    finally:
        if stall is not None:
            stall.close()


def case_environment(case: Case, with_webgl: bool) -> dict[str, str]:
    """The environment of swb for `case`: with a WebGL build, the GPU process
    runs on llvmpipe only (`webgl.swb_llvmpipe_environment`), for every case;
    then the case's own variables."""
    env = webgl.swb_llvmpipe_environment() if with_webgl else {}
    env.update(dict(case.env))
    return env


def _run_case(
    case: Case, binary: Path, root: Path, port: int, env: dict[str, str], zoom: float = 1.0
) -> RunResult:
    directory = root / case.name
    index = write_case(case, directory, port)
    # `{dir}` in an option is the directory of the case (a fixture to
    # replay); a case with a `url` opens that URL, not `index.html`.
    extra = [arg.replace("{dir}", str(directory.resolve())) for arg in case.swb_args]
    command = swb.hostile_command(
        binary,
        case.url or index.resolve().as_uri(),
        scaled_viewport(VIEWPORT, zoom),
        math.ceil(case.time_limit_s),
        directory / "boxes.json",
        directory / "screenshot.png",
        extra,
        zoom,
    )
    cap = min(2 * case.rss_limit_mib, MAX_RSS_CAP_MIB)
    log.info("running %s", " ".join(command))
    return run_limited(
        command, directory / "swb.log", KILL_FACTOR * case.time_limit_s, cap, POLL_S, env
    )


def format_line(case: Case, run: RunResult, result: str) -> str:
    """One output line: name, time, peak memory, result."""
    return f"{case.name:34} {run.wall_s:6.2f} s {run.peak_mib:7.0f} MiB  {result}"


def select(names: list[str], media: bool = False, webgl: bool = False) -> list[Case] | None:
    """Returns the cases for `names` (all if empty; with `media`, all that
    need a media build; with `webgl`, all that need a WebGL build), or None
    if a name is unknown."""
    if not names:
        return [case for case in CASES if (case.media or not media) and (case.webgl or not webgl)]
    by_name = {case.name: case for case in CASES}
    unknown = [name for name in names if name not in by_name]
    if unknown:
        log.error("unknown case: %s (see --list)", ", ".join(unknown))
        return None
    return [by_name[name] for name in names]


def skip_reason(case: Case, media: bool, webgl: bool, zoom: float) -> str | None:
    """Why a build with or without `media` and `webgl` does not run `case` at `zoom`."""
    if case.media_only and not media:
        return "needs a media build: just hostile-media"
    if case.webgl and not webgl:
        return "needs a WebGL build: just hostile-webgl"
    if zoom != 1 and sets_own_size(case):
        return "its own --size or --scale; not run at a zoom"
    return None


def run_cases(
    cases: list[Case], jobs: int, run: Callable[[Case], RunResult]
) -> Iterator[tuple[Case, RunResult]]:
    """Runs `jobs` cases at a time and gives the results in the order of `cases`."""
    if jobs == 1:
        yield from ((case, run(case)) for case in cases)
        return
    pool = ThreadPoolExecutor(jobs)
    try:
        yield from zip(cases, pool.map(run, cases), strict=True)
    finally:
        # Ctrl+C: the cases that run end within their limits, the others do not start.
        pool.shutdown(cancel_futures=True)


def list_cases(media: bool = False, webgl: bool = False) -> int:
    """Prints the cases (with `media`, those that need a media build; with
    `webgl`, those that need a WebGL build) with their limits and
    descriptions."""
    for case in CASES:
        if (media and not case.media) or (webgl and not case.webgl):
            continue
        note = f"  [known failure: {case.known_failure}]" if case.known_failure else ""
        note += "  [media build]" if case.media else ""
        note += "  [WebGL build]" if case.webgl else ""
        print(f"{case.name:34} {case.time_limit_s:4g} s {case.rss_limit_mib:5g} MiB  ", end="")
        print(f"{case.description}{note}")
    return 0


def hostile(
    names: list[str],
    swb_path: Path | None,
    list_only: bool,
    keep: bool,
    media: bool = False,
    webgl: bool = False,
    zoom: float = 1.0,
    jobs: int = JOBS,
) -> int:
    """Runs the cases, `jobs` at a time (with `media` and no names: the cases that need a media
    build; with `webgl`, those that need a WebGL build) and prints one line
    per case and a summary. With `zoom` other than 1 each case runs in a 1280 x 800
    device px window at that page zoom (ADR 0063 section 6; results in
    `out/hostile-zoom-Z`); a case with its own `--size` or `--scale` is skipped.
    Returns 1 if a case fails that is not a known failure, or a known failure passes."""
    if not valid_zoom(zoom):
        log.error("--zoom must be from %g to %g", MIN_ZOOM, MAX_ZOOM)
        return 2
    if jobs < 1:
        log.error("--jobs must be 1 or more")
        return 2
    if list_only:
        return list_cases(media, webgl)
    cases = select(names, media, webgl)
    if cases is None:
        return 2
    if problems := [f"{case.name}: {text}" for case in cases if (text := limit_problem(case))]:
        log.error("bad cases (docs/testing.md, Hostile-page set):\n  %s", "\n  ".join(problems))
        return 2
    binary = swb.find_swb(swb_path)
    if binary is None:
        log.error("swb binary not found; build it (`just build`) or pass --swb PATH")
        return 1
    if "debug" in binary.parts:
        log.warning("%s is a debug build; times and memory are not representative", binary)
    root = zoom_root(zoom)
    failed: list[str] = []
    counts: dict[str, int] = {}
    total = 0.0
    with_media = has_media(binary)
    with_webgl = has_webgl(binary)
    runnable = []
    for case in cases:
        if reason := skip_reason(case, with_media, with_webgl, zoom):
            print(f"{case.name:34} skipped ({reason})")
            counts[SKIPPED] = counts.get(SKIPPED, 0) + 1
        else:
            runnable.append(case)

    def run_one(case: Case) -> RunResult:
        return run_case(case, binary, root, with_webgl, zoom)

    def finish(case: Case, run: RunResult, busy: bool = False) -> None:
        nonlocal total
        result, passed = verdict(case, classify(case, run), zoom)
        note = BUSY_NOTE if busy and not passed else ""
        print(format_line(case, run, result + note), flush=True)
        counts[result] = counts.get(result, 0) + 1
        total += run.wall_s
        if not passed:
            failed.append(case.name)
        if passed and not keep:
            shutil.rmtree(root / case.name, ignore_errors=True)

    start = time.monotonic()
    jobs = min(jobs, max(1, len(runnable)))
    again = []
    for case, run in run_cases(runnable, jobs, run_one):
        if jobs > 1 and can_be_load(case, run):
            result = f"{classify(case, run)} beside other cases, runs again"
            print(format_line(case, run, result), flush=True)
            again.append(case)
        else:
            finish(case, run)
    for case in again:
        load = Load()
        run = run_one(case)
        finish(case, run, is_busy(load.others(), os.cpu_count() or 1))
    if jobs > 1:
        print(f"{jobs} at a time, {time.monotonic() - start:.0f} s, {len(again)} again alone")
    summary = ", ".join(f"{count} {result}" for result, count in counts.items())
    print(f"{len(cases)} cases, {total:.1f} s: {summary}")
    if failed:
        print(f"FAILED: {', '.join(failed)} (logs in {root})")
    return 1 if failed else 0
