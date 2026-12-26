"""`swbtools gui-zoom --robust`: the parts that need no display (the cases and their skips,
the report, the helper page server, the command line).

The checks themselves run in a real GUI on a private Xvfb (`swbtools gui-zoom --robust`);
they are not in pytest: the whole set takes about a minute on the default build and a
build with all features, and needs a display server and the release build.
"""

import json
import time
import urllib.request
from pathlib import Path

import pytest

from swbtools import cli, gui_zoom_robust, live_stream
from swbtools.gui_checks import Result
from swbtools.gui_zoom_robust import Case, CaseResult, Context, LoadServer


def context(media: bool = False, webgl: bool = False) -> Context:
    return Context(Path("swb"), Path(), media, webgl)


def test_the_set_has_the_cases_of_the_brief():
    names = [case.name for case in gui_zoom_robust.cases()]
    assert names == [
        "fast-presses",
        "script-page-extremes",
        "zoom-while-loading",
        "fullscreen",
        "pointer-lock",
        "webgl-canvas",
        "video",
    ]
    by_name = {case.name: case for case in gui_zoom_robust.cases()}
    assert by_name["webgl-canvas"].needs == "webgl"
    assert by_name["video"].needs == "media"


def test_a_case_that_the_build_cannot_run_is_skipped_not_passed():
    by_name = {case.name: case for case in gui_zoom_robust.cases()}
    assert gui_zoom_robust.skip_reason(by_name["webgl-canvas"], context()) == "skipped (no webgl)"
    assert gui_zoom_robust.skip_reason(by_name["video"], context()) == "skipped (no media)"
    assert gui_zoom_robust.skip_reason(by_name["fullscreen"], context()) is None
    outcome = gui_zoom_robust.run_case(by_name["video"], context())
    assert outcome.skipped == "skipped (no media)"
    assert outcome.result.checks == []


def test_a_missing_fixture_skips_the_case():
    missing = Case("x", lambda c, r: None, fixtures=(Path("/nonexistent/fixture"),))
    assert gui_zoom_robust.skip_reason(missing, context()) == "skipped (no fixture fixture)"


def test_a_panic_in_the_log_fails_the_case_and_an_error_is_a_failed_check():
    def run(context: Context, result: Result) -> None:
        result.log_lines.append("thread 'main' panicked at src/x.rs:1")
        raise RuntimeError("boom")

    outcome = gui_zoom_robust.run_case(Case("x", run), context())
    failed = [c.name for c in outcome.result.checks if not c.passed]
    assert failed == ["the case completes", "no panic in the GUI log"]


def test_a_gui_that_does_not_answer_fails_the_case():
    def run(context: Context, result: Result) -> None:
        raise gui_zoom_robust.Unresponsive("no answer to page.evaluate in 10 s")

    outcome = gui_zoom_robust.run_case(Case("x", run), context())
    names = [(c.name, c.passed) for c in outcome.result.checks]
    assert names == [("the GUI answers within 10 s", False), ("no panic in the GUI log", True)]


def test_the_counts_and_the_report_name_the_skipped_cases(capsys):
    passing, failing = Result(), Result()
    passing.expect("a", True)
    failing.expect("b", False, "zoom 1.0")
    outcomes = [
        CaseResult("one", passing, None, 1.0),
        CaseResult("two", failing, None, 2.0),
        CaseResult("three", Result(), "skipped (no webgl)"),
    ]
    assert gui_zoom_robust.counts(outcomes) == {"passed": 1, "failed": 1, "skipped_cases": 1}
    gui_zoom_robust.report(outcomes, False)
    out = capsys.readouterr().out
    assert "three: skipped (no webgl)" in out
    assert "FAIL b  zoom 1.0" in out
    assert "1 checks passed, 1 failed, 1 cases skipped" in out
    gui_zoom_robust.report(outcomes, True)
    data = json.loads(capsys.readouterr().out)
    assert data["passed"] is False
    assert [c["skipped"] for c in data["cases"]] == [None, None, "skipped (no webgl)"]


def test_the_fixture_arguments_replay_with_the_fixture_clock():
    fixture = Path(__file__).resolve().parents[2] / "fixtures" / "pages" / "wikipedia-web-browser"
    if not fixture.is_dir():
        pytest.skip("the fixture is not in this checkout")
    plain = gui_zoom_robust.fixture_arguments(fixture, False)
    assert plain[:3] == ["--replay", str(fixture), "--test-fonts"]
    assert "--js" not in plain
    script = gui_zoom_robust.fixture_arguments(fixture, True)
    assert "--js" in script
    assert script[script.index("--now") + 1].isdigit()
    assert script[-1].startswith("https://")


def test_the_png_is_a_valid_small_picture():
    from io import BytesIO

    from PIL import Image

    image = Image.open(BytesIO(gui_zoom_robust.png(20)))
    assert image.size == (20, 20)
    image.load()


def test_the_load_server_sends_the_page_in_two_halves():
    LoadServer.PAUSE_S = 0.6
    LoadServer.IMAGE_S = 0.9
    server = LoadServer()
    try:
        start = time.monotonic()
        with urllib.request.urlopen(server.url, timeout=10) as response:
            first = response.read(len(LoadServer.FIRST))
            first_at = time.monotonic() - start
            rest = response.read()
            end = time.monotonic() - start
        assert first == LoadServer.FIRST
        assert rest == LoadServer.SECOND
        assert first_at < 0.4 and end >= 0.6
        base = server.url.rsplit("/", 1)[0]
        with urllib.request.urlopen(f"{base}/slow.png", timeout=10) as image:
            data = image.read()
        assert data.startswith(b"\x89PNG")
        assert time.monotonic() - start >= 0.9
        assert len(server.started) == 1
    finally:
        server.close()
        LoadServer.PAUSE_S = 3.0
        LoadServer.IMAGE_S = 4.0


def test_the_silent_video_has_no_audio_track():
    video = (
        Path(__file__).resolve().parents[2] / "fixtures" / "media" / gui_zoom_robust.SILENT_VIDEO
    )
    if not video.is_file():
        pytest.skip("the fixture is not in this checkout")
    answer = live_stream.has_audio_stream(video)
    if answer is None:
        pytest.skip("ffprobe is not installed")
    assert answer is False
    with_audio = video.with_name("mp4-h264-high-aac.mp4")
    if with_audio.is_file():
        assert live_stream.has_audio_stream(with_audio) is True


def test_the_video_case_is_skipped_without_ffprobe(monkeypatch):
    video = next(c for c in gui_zoom_robust.cases() if c.name == "video")
    assert video.programs == ("ffprobe",)
    monkeypatch.setattr(gui_zoom_robust.shutil, "which", lambda name: None)
    fixtures = video.fixtures
    video = Case(video.name, video.run, video.needs, ())  # without the fixture check
    assert gui_zoom_robust.skip_reason(video, context(media=True)) is None
    video = Case(video.name, video.run, video.needs, fixtures, ("ffprobe",))
    reason = gui_zoom_robust.skip_reason(video, context(media=True))
    assert reason == "skipped (no ffprobe)" or reason.startswith("skipped (no fixture")


@pytest.mark.parametrize(
    "line",
    [
        "[2026-12-26T10:00:00Z WARN  swb_gpu::process] the GPU process exited",
        "[2026-12-26T10:00:00Z ERROR swb_gl_ffi::context] eglMakeCurrent failed",
        "[2026-12-26T10:00:00Z WARN  swb::gui] WebGL context lost",
        "ERROR swb_gpu_ipc::message: bad frame",
        "WARN swb_engine: gl context creation failed",
    ],
)
def test_the_gpu_error_pattern_matches_log_lines_of_the_gpu_process(line):
    assert gui_zoom_robust.GPU_ERROR.search(line)


@pytest.mark.parametrize(
    "line",
    [
        "[2026-12-26T10:00:00Z INFO  swb_gpu::process] started",
        "[2026-12-26T10:00:00Z WARN  swb_style::cascade] unsupported property",
        "[2026-12-26T10:00:00Z DEBUG swb::gui] frame at=1",
    ],
)
def test_the_gpu_error_pattern_ignores_other_lines(line):
    assert not gui_zoom_robust.GPU_ERROR.search(line)


class FakeGui:
    """A GUI whose zoom follows a list of values, one per read."""

    def __init__(self, zooms, dpr=1.5):
        self.zooms = list(zooms)
        self.value = self.zooms[0]
        self.dpr_value = dpr

    def zoom(self):
        if self.zooms:
            self.value = self.zooms.pop(0)
        return self.value

    def wait_zoom(self, zoom, timeout_s=5.0):
        value = self.zoom()
        while abs(value - zoom) > 1e-6 and self.zooms:
            value = self.zoom()
        return value

    def dpr(self):
        return self.dpr_value


def expectations(gui, zoom):
    result = Result()
    gui_zoom_robust.expect_zoom(gui, result, "x", zoom, stable_s=0)
    return result.checks


def test_expect_zoom_passes_when_the_zoom_stays():
    checks = expectations(FakeGui([1.25, 1.5, 1.5]), 1.5)
    assert [c.passed for c in checks] == [True]


def test_expect_zoom_fails_when_the_zoom_moves_after_it_showed():
    # 5 shows, then a queued press... (here a step back) changes it.
    checks = expectations(FakeGui([4.0, 5.0, 4.0], dpr=5.0), 5.0)
    assert [c.passed for c in checks] == [False]


def test_expect_zoom_fails_when_the_zoom_never_comes_or_dpr_differs():
    assert [c.passed for c in expectations(FakeGui([1.0, 1.1]), 1.5)] == [False]
    assert [c.passed for c in expectations(FakeGui([1.5, 1.5], dpr=1.0), 1.5)] == [False]


class SteppingGui(FakeGui):
    """`step_to`: each chord changes the zoom by one step of `steps`."""

    def __init__(self, steps):
        super().__init__([steps[0]])
        self.steps = steps
        self.index = 0
        self.chords = []

    def zoom(self):
        return self.steps[self.index]

    def chord(self, keys):
        self.chords.append(keys)
        self.index = min(self.index + 1, len(self.steps) - 1)

    def dpr(self):
        return self.steps[self.index]

    def wait_zoom(self, zoom, timeout_s=5.0):
        return self.zoom()


def test_step_to_presses_until_the_zoom_is_there(monkeypatch):
    monkeypatch.setattr(gui_zoom_robust.time, "sleep", lambda s: None)
    gui = SteppingGui([1.0, 1.1, 1.25, 1.5])
    result = Result()
    gui_zoom_robust.step_to(gui, result, "equal", 1.5, "in fullscreen")
    assert len(gui.chords) == 3 and gui.chords[0] == ["Control_L", "equal"]
    assert [c.passed for c in result.checks] == [True]
    # The target is never reached: at most 20 presses, and the check fails.
    gui = SteppingGui([1.0, 1.1])
    result = Result()
    gui_zoom_robust.step_to(gui, result, "equal", 5.0, "x")
    assert len(gui.chords) == 20 and [c.passed for c in result.checks] == [False]


def test_the_command_line_takes_robust_and_case():
    parser = cli.build_parser()
    args = parser.parse_args(["gui-zoom", "--robust", "--case", "fullscreen", "--case", "video"])
    assert args.robust and args.case == ["fullscreen", "video"]
    plain = parser.parse_args(["gui-zoom"])
    assert not plain.robust and plain.case is None
    hostile = parser.parse_args(["hostile", "--zoom", "0.25", "a"])
    assert hostile.zoom == 0.25 and hostile.names == ["a"]
    assert parser.parse_args(["hostile"]).zoom == 1.0


def test_an_unknown_case_is_an_error():
    with pytest.raises(FileNotFoundError, match="unknown case"):
        gui_zoom_robust.run(Path(__file__), False, ["nope"])


def test_the_gpu_renderer_is_read_from_the_debug_line_of_the_gpu_process():
    lines = [
        "[2026-12-26T10:00:00Z DEBUG swb::gui] frame at=1",
        "[2026-12-26T10:00:01Z DEBUG swb_gpu::server] display Egl: Mesa llvmpipe "
        "(LLVM 19.1.7, 256 bits) (OpenGL ES 3.2 Mesa 25.0.7)",
    ]
    assert "llvmpipe" in gui_zoom_robust.gpu_renderer(lines)
    assert gui_zoom_robust.gpu_renderer(lines[:1]) is None
    assert gui_zoom_robust.gpu_renderer([]) is None
