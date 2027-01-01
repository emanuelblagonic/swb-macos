"""The hostile-page set: registry, classification and the watchdog."""

import os
import re
import sys
import threading
import time

import pytest

from swbtools import hostile
from swbtools.hostile_cases import CASES, MAX_PAGE_BYTES, Case, Page
from swbtools.reference import f32


def fake_case(**changes: object) -> Case:
    fields = {
        "name": "fake",
        "description": "fake",
        "build": lambda: Page("<p>x"),
        "time_limit_s": 5.0,
        "rss_limit_mib": 1024,
    }
    return Case(**{**fields, **changes})


def fake_run(**changes: object) -> hostile.RunResult:
    fields = {"returncode": 0, "wall_s": 1.0, "peak_mib": 100.0, "killed": None, "log": ""}
    return hostile.RunResult(**{**fields, **changes})


# --- The registry ----------------------------------------------------------


def test_names_are_unique_and_safe_as_directory_names():
    names = [case.name for case in CASES]
    assert len(names) == len(set(names))
    assert all(re.fullmatch(r"[a-z0-9]+(-[a-z0-9]+)*", name) for name in names)


def test_cases_have_descriptions_and_sane_limits():
    assert [problem for case in CASES if (problem := hostile.limit_problem(case))] == []


@pytest.mark.parametrize(
    ("changes", "text"),
    [
        ({"time_limit_s": 40.5}, "time_limit_s is 40.5, the maximum is 40"),
        ({"rss_limit_mib": 2049}, "rss_limit_mib is 2049, the maximum is 2048"),
        ({"rss_limit_mib": 4097, "media_only": True}, "the maximum is 4096"),
        ({"description": " "}, "no description"),
        ({"known_failure": ""}, "known_failure"),
    ],
)
def test_a_case_past_the_limits_is_refused_before_any_run(changes, text, monkeypatch, caplog):
    case = fake_case(**changes)
    assert text in (hostile.limit_problem(case) or "")
    monkeypatch.setattr(hostile, "select", lambda *_: [case])
    monkeypatch.setattr(hostile.swb, "find_swb", lambda _: pytest.fail("looked for the binary"))
    assert hostile.hostile([case.name], None, list_only=False, keep=False) == 2
    assert text in caplog.text


def test_every_case_generates_a_bounded_page():
    for case in CASES:
        page = case.build()
        assert page.html.strip(), case.name
        assert page.size() < MAX_PAGE_BYTES, case.name
        for name in page.files:
            # A subdirectory is fine (the body files of a fixture); the
            # path stays inside the case directory.
            assert not name.startswith("/") and ".." not in name, case.name
            assert name != "index.html", case.name


def test_the_known_failures_of_the_backlog_are_in_the_set():
    known = {case.name for case in CASES if case.known_failure}
    assert "nest-div-100000" in known


def test_select_finds_cases_by_name():
    assert hostile.select([]) == CASES
    chosen = hostile.select([CASES[1].name, CASES[0].name]) or []
    assert [c.name for c in chosen] == [CASES[1].name, CASES[0].name]
    assert hostile.select(["no-such-case"]) is None


def test_select_finds_the_media_cases():
    media = hostile.select([], media=True) or []
    assert media and all(case.media for case in media)
    assert {case.name for case in media} == {case.name for case in CASES if case.media}
    assert "media-16-videos-at-the-frame-size-limit" in {case.name for case in media}
    assert all(case.media for case in CASES if case.media_only)


def test_a_binary_without_media_skips_the_media_only_cases(tmp_path, capsys):
    plain = tmp_path / "plain"
    plain.write_text("#!/bin/sh\necho 'swb 0.1.0'\n")
    plain.chmod(0o755)
    with_media = tmp_path / "media"
    with_media.write_text("#!/bin/sh\necho 'swb 0.1.0'\necho 'FFmpeg 9.0.2 (LGPL)'\n")
    with_media.chmod(0o755)
    assert not hostile.has_media(plain)
    assert hostile.has_media(with_media)
    assert not hostile.has_media(tmp_path / "missing")
    only = [case for case in CASES if case.media_only][:1]
    assert hostile.hostile([c.name for c in only], plain, False, False) == 0
    assert "skipped (needs a media build" in capsys.readouterr().out


def test_select_finds_the_webgl_cases():
    cases = hostile.select([], webgl=True) or []
    assert cases and all(case.webgl for case in cases)
    assert {case.name for case in cases} == {case.name for case in CASES if case.webgl}
    for name in ("webgl-endless-shader", "webgl-1000-contexts", "webgl-draw-of-2-31-vertices"):
        assert name in {case.name for case in cases}


def test_a_binary_without_webgl_skips_the_webgl_cases(tmp_path, capsys):
    plain = tmp_path / "plain"
    plain.write_text("#!/bin/sh\necho 'swb 0.1.0'\necho 'webgl: not in this build'\n")
    plain.chmod(0o755)
    with_webgl = tmp_path / "webgl"
    with_webgl.write_text("#!/bin/sh\necho 'swb 0.1.0'\necho 'webgl: in this build (x)'\n")
    with_webgl.chmod(0o755)
    assert not hostile.has_webgl(plain)
    assert hostile.has_webgl(with_webgl)
    assert not hostile.has_webgl(tmp_path / "missing")
    only = [case for case in CASES if case.webgl][:1]
    assert hostile.hostile([c.name for c in only], plain, False, False) == 0
    assert "skipped (needs a WebGL build" in capsys.readouterr().out


def test_a_webgl_build_runs_every_case_on_llvmpipe(monkeypatch):
    llvmpipe = {"__EGL_VENDOR_LIBRARY_FILENAMES": "mesa.json", "LIBGL_ALWAYS_SOFTWARE": "1"}
    monkeypatch.setattr(hostile.webgl, "swb_llvmpipe_environment", lambda: dict(llvmpipe))
    plain = fake_case()
    short = fake_case(env=(("SWB_GPU_DEADLINE_MS", "1500"),))
    assert hostile.case_environment(plain, False) == {}
    assert hostile.case_environment(plain, True) == llvmpipe
    assert hostile.case_environment(short, True) == {**llvmpipe, "SWB_GPU_DEADLINE_MS": "1500"}


def test_write_case_writes_the_page_and_its_files(tmp_path):
    case = fake_case(build=lambda: Page("<p>x", {"a.svg": "<svg/>", "b.bin": b"\x00\x01"}))
    index = hostile.write_case(case, tmp_path / "fake")
    assert index.read_text() == "<p>x"
    assert (tmp_path / "fake" / "a.svg").read_text() == "<svg/>"
    assert (tmp_path / "fake" / "b.bin").read_bytes() == b"\x00\x01"


def test_write_case_replaces_the_port_of_the_stall_server(tmp_path):
    files = {"a.js": "x(__PORT__)", "b.bin": b"__PORT__"}
    case = fake_case(build=lambda: Page("<p>__PORT__", files))
    index = hostile.write_case(case, tmp_path / "fake", 4321)
    assert index.read_text() == "<p>4321"
    assert (tmp_path / "fake" / "a.js").read_text() == "x(4321)"
    assert (tmp_path / "fake" / "b.bin").read_bytes() == b"__PORT__"


def test_stall_server_never_answers_or_answers_slowly(monkeypatch):
    import socket

    monkeypatch.setattr(hostile.StallServer, "SLOW_S", 0.2)
    request = b"GET /x HTTP/1.1\r\nHost: x\r\n\r\n"
    never = hostile.StallServer("never")
    slow = hostile.StallServer("slow")
    try:
        with socket.create_connection(("127.0.0.1", never.port)) as connection:
            connection.sendall(request)
            connection.settimeout(0.5)
            with pytest.raises(TimeoutError):
                connection.recv(100)
        with socket.create_connection(("127.0.0.1", slow.port)) as connection:
            connection.sendall(request)
            connection.settimeout(5)
            answer = b""
            while not answer.endswith(b"ok"):
                answer += connection.recv(1000)
            assert answer.startswith(b"HTTP/1.1 200 OK")
            assert b"Access-Control-Allow-Origin: *" in answer
    finally:
        never.close()
        slow.close()


def _media_answer(port: int, range_header: str | None = None, wait_s: float = 5.0) -> bytes:
    """The bytes that the stall server sends for `/a.bin` within `wait_s`."""
    import socket

    request = "GET /a.bin HTTP/1.1\r\nHost: x\r\n"
    if range_header:
        request += f"Range: {range_header}\r\n"
    data = b""
    with socket.create_connection(("127.0.0.1", port)) as connection:
        connection.sendall((request + "\r\n").encode())
        connection.settimeout(wait_s)
        try:
            while chunk := connection.recv(1 << 16):
                data += chunk
        except TimeoutError:
            pass
    return data


def test_stall_server_endless_mode_sends_the_file_and_holds(tmp_path, monkeypatch):
    monkeypatch.setattr(hostile.StallServer, "HOLD_S", 0.5)
    (tmp_path / "a.bin").write_bytes(b"x" * 1000)
    endless = hostile.StallServer("endless", tmp_path)
    skip = hostile.StallServer("endless-skip", tmp_path)
    try:
        head, _, body = _media_answer(endless.port, wait_s=0.3).partition(b"\r\n\r\n")
        assert head.startswith(b"HTTP/1.1 200 OK") and b"Content-Length" not in head
        assert body == b"x" * 1000, "the file, then nothing while the connection is open"
        _, _, body = _media_answer(skip.port, wait_s=2).partition(b"\r\n\r\n")
        assert body.startswith(b"x" * 1000)
        assert body[1000:1008] == (1 << 16).to_bytes(4, "big") + b"free"
        assert len(body) > 1000 + (1 << 16)
    finally:
        endless.close()
        skip.close()


def test_stall_server_lies_from_the_second_range_answer_on(tmp_path):
    (tmp_path / "a.bin").write_bytes(bytes(range(256)) * 512)
    shift = hostile.StallServer("lie-range", tmp_path)
    total = hostile.StallServer("lie-total", tmp_path)
    try:
        first = _media_answer(shift.port, "bytes=0-")
        assert b"Content-Range: bytes 0-131071/131072" in first
        # Each answer closes after 64 KiB of its body.
        assert len(first.partition(b"\r\n\r\n")[2]) == 64 << 10
        assert b"Content-Range: bytes 65537-131071/131072" in _media_answer(
            shift.port, "bytes=65536-"
        )
        assert b"/131072\r\n" in _media_answer(total.port, "bytes=0-")
        assert b"/131073\r\n" in _media_answer(total.port, "bytes=65536-")
        assert b"/131074\r\n" in _media_answer(total.port, "bytes=65536-")
    finally:
        shift.close()
        total.close()


def test_stall_server_big_mode_sends_the_whole_body(monkeypatch):
    import socket

    monkeypatch.setattr(hostile.StallServer, "BIG_MIB", 2)
    big = hostile.StallServer("big")
    try:
        with socket.create_connection(("127.0.0.1", big.port)) as connection:
            connection.sendall(b"GET /x HTTP/1.1\r\nHost: x\r\n\r\n")
            connection.settimeout(5)
            data = b""
            while chunk := connection.recv(1 << 20):
                data += chunk
        head, _, body = data.partition(b"\r\n\r\n")
        assert b"Content-Length: 2097152" in head
        assert len(body) == 2 << 20
    finally:
        big.close()


# --- Classification --------------------------------------------------------


@pytest.mark.parametrize(
    ("run", "expected"),
    [
        (fake_run(), "ok"),
        (fake_run(wall_s=5.5), "slow"),
        (fake_run(killed="time", returncode=-9, wall_s=10.0), "slow"),
        (fake_run(peak_mib=1500), "memory"),
        (fake_run(killed="memory", returncode=-9, peak_mib=2100), "memory"),
        (fake_run(returncode=101), "panic"),
        (fake_run(log="thread 'main' panicked at src/x.rs:1"), "panic"),
        (fake_run(returncode=-11), "error"),
        (fake_run(returncode=1), "error"),
        (fake_run(returncode=-9, killed="memory", peak_mib=2100, log="panicked"), "panic"),
    ],
)
def test_classify(run, expected):
    assert hostile.classify(fake_case(), run) == expected


def test_classify_uses_the_limits_of_the_case():
    case = fake_case(time_limit_s=20, rss_limit_mib=2048)
    assert hostile.classify(case, fake_run(wall_s=15, peak_mib=1500)) == "ok"


def test_classify_reports_a_limit_that_did_not_act():
    case = fake_case(expect_log="too deep")
    assert hostile.classify(case, fake_run(log="boxes too deep")) == "ok"
    assert hostile.classify(case, fake_run(log="")) == "inactive"


def test_classify_reports_a_forbidden_warning():
    case = fake_case(forbid_log="are watched")
    assert hostile.classify(case, fake_run(log="")) == "ok"
    assert hostile.classify(case, fake_run(log="images are watched")) == "error"


def test_known_failures_must_fail():
    plain = fake_case()
    known = fake_case(known_failure="bug")
    assert hostile.verdict(plain, "ok") == ("ok", True)
    assert hostile.verdict(plain, "slow") == ("slow", False)
    assert hostile.verdict(known, "memory") == ("known failure", True)
    assert hostile.verdict(known, "ok") == ("unexpected pass", False)


# --- The watchdog ----------------------------------------------------------


def python(code: str) -> list[str]:
    return [sys.executable, "-c", code]


SLEEP_FOREVER = "import time; time.sleep(60)"


def test_run_limited_reports_exit_status_output_and_time(tmp_path):
    run = hostile.run_limited(
        python("import sys; print('hello'); sys.exit(3)"), tmp_path / "log", 10, 4096
    )
    assert run.returncode == 3
    assert run.killed is None
    assert "hello" in run.log
    assert 0 < run.wall_s < 5
    assert run.peak_mib > 0


def test_run_limited_kills_a_process_over_the_memory_cap(tmp_path):
    code = (
        "import time\n"
        "blocks = []\n"
        "while True:\n"
        "    blocks.append(bytearray(b'x' * (16 << 20)))\n"
        "    time.sleep(0.01)\n"
    )
    run = hostile.run_limited(python(code), tmp_path / "log", 30, 300, poll_s=0.02)
    assert run.killed == "memory"
    assert run.returncode == -9
    assert 300 < run.peak_mib < 1500
    assert run.wall_s < 20


def test_run_limited_kills_a_process_over_the_time_limit(tmp_path):
    run = hostile.run_limited(python(SLEEP_FOREVER), tmp_path / "log", 0.3, 4096)
    assert run.killed == "time"
    assert run.wall_s < 10
    assert hostile.classify(fake_case(), run) == "slow"


def test_run_limited_kills_the_children_of_the_process(tmp_path):
    code = f"import subprocess, sys; subprocess.run([sys.executable, '-c', {SLEEP_FOREVER!r}])"
    run = hostile.run_limited(python(code), tmp_path / "log", 0.3, 4096)
    assert run.killed == "time"
    assert run.wall_s < 10


def test_run_limited_counts_the_memory_of_the_children(tmp_path):
    # The child holds 200 MiB while its parent holds little (a GPU process).
    child = "import time; b = bytearray(b'x' * (200 << 20)); time.sleep(1.5)"
    code = f"import subprocess, sys; subprocess.run([sys.executable, '-c', {child!r}])"
    run = hostile.run_limited(python(code), tmp_path / "log", 30, 4096, poll_s=0.02)
    assert run.killed is None
    assert 200 < run.peak_mib < 600


def test_run_limited_adds_the_environment(tmp_path):
    code = "import os; print(os.environ['SWB_HOSTILE_TEST'])"
    run = hostile.run_limited(
        python(code), tmp_path / "log", 10, 4096, extra_env={"SWB_HOSTILE_TEST": "yes"}
    )
    assert run.returncode == 0
    assert "yes" in run.log


def test_children_lists_the_child_processes():
    import subprocess

    child = subprocess.Popen([sys.executable, "-c", SLEEP_FOREVER])
    try:
        deadline = time.monotonic() + 5
        while child.pid not in hostile.children(os.getpid()) and time.monotonic() < deadline:
            time.sleep(0.02)
        assert child.pid in hostile.children(os.getpid())
    finally:
        child.kill()
        child.wait()
    assert hostile.children(-1) == []


def test_run_limited_kills_the_process_on_ctrl_c(tmp_path, monkeypatch):
    pid_file = tmp_path / "pid"
    code = f"import os, time; open({str(pid_file)!r}, 'w').write(str(os.getpid())); time.sleep(60)"
    sleep = time.sleep

    def interrupt(seconds: float) -> None:
        sleep(seconds)
        if pid_file.exists() and pid_file.read_text():
            raise KeyboardInterrupt

    monkeypatch.setattr(hostile.time, "sleep", interrupt)
    with pytest.raises(KeyboardInterrupt):
        hostile.run_limited(python(code), tmp_path / "log", 30, 4096, poll_s=0.02)
    with pytest.raises(ProcessLookupError):
        os.kill(int(pid_file.read_text()), 0)


# --- The page zoom (M24 step 6a) --------------------------------------------


def test_the_command_at_zoom_1_is_the_command_of_today(tmp_path):
    command = hostile.swb.hostile_command(
        tmp_path / "swb", "file:///x", (1280, 800), 5, tmp_path / "b.json", tmp_path / "s.png"
    )
    assert command[command.index("--size") + 1] == "1280x800"
    assert "--scale" not in command
    scaled = hostile.swb.hostile_command(
        tmp_path / "swb",
        "file:///x",
        hostile.scaled_viewport(hostile.VIEWPORT, 1.0),
        5,
        tmp_path / "b.json",
        tmp_path / "s.png",
        scale=1.0,
    )
    assert scaled == command


@pytest.mark.parametrize(
    ("zoom", "size", "scale"),
    [(0.25, "5120x3200", "0.25"), (5, "256x160", "5"), (1.1, "1163.6364x727.2727", "1.1")],
)
def test_a_zoom_runs_a_window_of_1280_by_800_device_px(tmp_path, zoom, size, scale):
    command = hostile.swb.hostile_command(
        tmp_path / "swb",
        "file:///x",
        hostile.scaled_viewport(hostile.VIEWPORT, zoom),
        5,
        tmp_path / "b.json",
        tmp_path / "s.png",
        ["--js"],
        zoom,
    )
    assert command[command.index("--size") + 1] == size
    assert command[command.index("--scale") + 1] == scale
    assert "--js" in command


def test_the_zoom_must_be_between_the_limits_of_the_engine():
    assert all(hostile.valid_zoom(z) for z in (0.25, 1, 1.1, 5, 5.0))
    assert not any(hostile.valid_zoom(z) for z in (0.24, 5.01, 0, -1, float("nan"), True, "2"))


def test_the_results_of_a_zoom_have_their_own_directory():
    assert hostile.zoom_root(1.0).name == "hostile"
    assert hostile.zoom_root(0.25).name == "hostile-zoom-0.25"
    assert hostile.zoom_root(5.0).name == "hostile-zoom-5"
    assert hostile.zoom_root(0.25).parent == hostile.zoom_root(1).parent


def test_a_case_with_its_own_size_or_scale_is_not_run_at_a_zoom(tmp_path, capsys):
    assert hostile.sets_own_size(fake_case(swb_args=("--full-page", "--scale", "8")))
    assert hostile.sets_own_size(fake_case(swb_args=("--size=10x10",)))
    assert not hostile.sets_own_size(fake_case(swb_args=("--js", "--full-page")))
    own_sized = {c.name for c in CASES if hostile.sets_own_size(c)}
    assert own_sized and all(
        "--scale" in " ".join(c.swb_args) or "--size" in " ".join(c.swb_args)
        for c in CASES
        if c.name in own_sized
    )
    plain = tmp_path / "plain"
    plain.write_text("#!/bin/sh\necho 'swb 0.1.0'\n")
    plain.chmod(0o755)
    own = next(c for c in CASES if hostile.sets_own_size(c))
    assert hostile.hostile([own.name], plain, False, False, zoom=0.25) == 0
    assert "skipped (its own --size or --scale" in capsys.readouterr().out


def test_a_zoom_out_of_range_is_an_error(capsys):
    assert hostile.hostile([], None, False, False, zoom=9) == 2
    assert hostile.hostile([], None, True, False, zoom=0) == 2


def test_a_known_failure_that_passes_at_a_zoom_is_a_line_not_a_failure():
    known = fake_case(known_failure="bug")
    assert hostile.verdict(known, "ok", 0.25) == (hostile.PASSES_AT_ZOOM, True)
    assert hostile.verdict(known, "ok", 1.0) == ("unexpected pass", False)
    assert hostile.verdict(known, "memory", 0.25) == ("known failure", True)
    plain = fake_case()
    assert hostile.verdict(plain, "slow", 0.25) == ("slow", False)


def fake_swb(tmp_path, version):
    binary = tmp_path / "swb"
    binary.write_text(f"#!/bin/sh\necho '{version}'\n")
    binary.chmod(0o755)
    return binary


@pytest.fixture
def commands(monkeypatch):
    """The commands that `hostile()` runs (a fake `run_limited`), in order."""
    seen = []

    def run_limited(command, log_file, max_wall_s, max_rss_mib, poll_s, env=None):
        seen.append(command)
        return fake_run()

    monkeypatch.setattr(hostile, "run_limited", run_limited)
    return seen


def run_hostile(tmp_path, monkeypatch, names, zoom, version="swb 0.1.0", **options):
    monkeypatch.chdir(tmp_path)
    monkeypatch.setattr(hostile, "zoom_root", lambda z: tmp_path / f"out-{z:g}")
    return hostile.hostile(names, fake_swb(tmp_path, version), False, False, zoom=zoom, **options)


def test_the_zoom_reaches_the_command_of_a_case(tmp_path, monkeypatch, commands):
    name = next(
        c.name
        for c in CASES
        if not c.media_only and not c.webgl and not c.server and not hostile.sets_own_size(c)
    )
    assert run_hostile(tmp_path, monkeypatch, [name], 0.25) == 0
    (command,) = commands
    assert command[command.index("--size") + 1] == "5120x3200"
    assert command[command.index("--scale") + 1] == "0.25"
    commands.clear()
    assert run_hostile(tmp_path, monkeypatch, [name], 1.0) == 0
    assert "--scale" not in commands[0]


def test_the_zoom_works_with_media_and_with_a_webgl_build(tmp_path, monkeypatch, commands):
    media = [c for c in CASES if c.media and not hostile.sets_own_size(c)]
    assert media
    version = "swb 0.1.0\nFFmpeg 1.0"
    assert hostile.has_media(fake_swb(tmp_path, version))
    run_hostile(tmp_path, monkeypatch, [], 1.1, version=version, media=True)
    assert commands, "no media case ran"
    assert all(command[command.index("--scale") + 1] == "1.1" for command in commands)
    assert all(command[command.index("--size") + 1] == "1163.6364x727.2727" for command in commands)
    commands.clear()
    monkeypatch.setattr(hostile.webgl, "swb_llvmpipe_environment", lambda: {"X": "1"})
    run_hostile(
        tmp_path, monkeypatch, [], 0.5, version="swb 0.1.0\nwebgl: in this build", webgl=True
    )
    assert commands, "no WebGL case ran"
    assert all(command[command.index("--scale") + 1] == "0.5" for command in commands)


@pytest.mark.parametrize("zoom", [0.3, 0.666667, 1.1, 1.75])
def test_a_fractional_zoom_gives_the_viewport_of_scaled_viewport(tmp_path, zoom):
    width, height = hostile.scaled_viewport(hostile.VIEWPORT, zoom)
    command = hostile.swb.hostile_command(
        tmp_path / "swb", "file:///x", (width, height), 5,
        tmp_path / "b.json", tmp_path / "s.png", [], zoom,
    )  # fmt: skip
    text = command[command.index("--size") + 1]
    got_width, got_height = (float(part) for part in text.split("x"))
    # swb reads the text as `f32`: it must give back the same single-precision value.
    assert f32(got_width) == width and f32(got_height) == height
    # The window in device px: the viewport times the zoom is 1280 x 800 within rounding.
    assert abs(got_width * f32(zoom) - 1280) < 0.01
    assert abs(got_height * f32(zoom) - 800) < 0.01


# --- Several cases at a time -------------------------------------------------


@pytest.fixture
def runs(monkeypatch, tmp_path):
    """`hostile()` with four plain cases, whose runs the test gives: `plan[NAME]` is the list of
    the results of its runs, in order."""
    plan: dict[str, list[hostile.RunResult]] = {}
    seen: list[str] = []
    lock = threading.Lock()

    def run_case(case, binary, root, with_webgl, zoom):
        with lock:
            seen.append(case.name)
            return plan[case.name].pop(0)

    monkeypatch.setattr(hostile, "run_case", run_case)
    monkeypatch.setattr(hostile, "zoom_root", lambda z: tmp_path / "out")

    def go(jobs: int, **results: list[hostile.RunResult]) -> tuple[int, list[str]]:
        seen.clear()
        plan.clear()
        plan.update({name: [fake_run()] for name in "abcd"} | results)
        monkeypatch.setattr(hostile, "CASES", [fake_case(name=name) for name in "abcd"])
        code = hostile.hostile([], fake_swb(tmp_path, "swb 0.1.0"), False, False, jobs=jobs)
        return code, list(seen)

    return go


def test_a_case_past_a_limit_beside_others_runs_again_alone(runs, capsys):
    slow, big = fake_run(wall_s=9.0), fake_run(peak_mib=2000.0)
    code, seen = runs(3, b=[slow, fake_run()], c=[big, fake_run()])
    assert code == 0 and sorted(seen[:4]) == list("abcd") and seen[4:] == ["b", "c"]
    text = capsys.readouterr().out
    assert "slow beside other cases, runs again" in text
    assert "memory beside other cases, runs again" in text
    assert "3 at a time" in text and "2 again alone" in text and "4 cases, 4.0 s: 4 ok" in text


def test_a_case_past_a_limit_alone_fails(runs, capsys, monkeypatch):
    slow = fake_run(wall_s=9.0)
    monkeypatch.setattr(hostile, "is_busy", lambda others, threads: False)
    assert runs(4, d=[slow, slow])[0] == 1
    text = capsys.readouterr().out
    assert "FAILED: d (" in text and hostile.BUSY_NOTE not in text
    monkeypatch.setattr(hostile, "is_busy", lambda others, threads: True)
    assert runs(4, d=[slow, slow])[0] == 1
    assert hostile.BUSY_NOTE in capsys.readouterr().out
    # One at a time, the first run counts.
    code, seen = runs(1, d=[slow])
    assert code == 1 and seen == list("abcd")


@pytest.mark.parametrize("bad", [{"log": "thread 'main' panicked at x.rs"}, {"returncode": 1}])
def test_a_panic_or_an_error_beside_others_does_not_run_again(bad, runs, capsys):
    code, seen = runs(4, a=[fake_run(**bad)])
    assert code == 1 and len(seen) == 4
    assert "FAILED: a (" in capsys.readouterr().out


def test_a_case_whose_limit_did_not_act_beside_others_runs_again():
    assert hostile.can_be_load(fake_case(expect_log="too many"), fake_run())


def test_a_slow_case_that_also_failed_in_another_way_does_not_run_again():
    assert hostile.can_be_load(fake_case(), fake_run(wall_s=9.0))
    assert hostile.can_be_load(fake_case(), fake_run(wall_s=10.0, killed="time", returncode=-9))
    assert not hostile.can_be_load(fake_case(), fake_run(wall_s=9.0, returncode=-11))
    assert not hostile.can_be_load(fake_case(forbid_log="bad"), fake_run(wall_s=9.0, log="bad"))


def test_the_results_come_in_the_order_of_the_cases(runs, capsys):
    assert runs(4)[0] == 0
    lines = capsys.readouterr().out.splitlines()
    assert [line.split()[0] for line in lines[:4]] == list("abcd")


def test_the_number_of_jobs_must_be_positive(runs):
    assert runs(0)[0] == 2
