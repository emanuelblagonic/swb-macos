"""`gui_latency.play` with a fake display (the order of the URL reads), and
the parts of the report and of the GUI's environment that need no display."""

from swbtools import gui_latency
from swbtools.traces import Event, Trace


class FakeDisplay:
    """Records what `play` sends."""

    def __init__(self) -> None:
        self.sent: list[str] = []

    def motion(self, x: int, y: int) -> None:
        self.sent.append(f"move {x},{y}")

    def button(self, button: int, pressed: bool) -> None:
        self.sent.append(f"{'press' if pressed else 'release'} {button}")


def test_a_url_read_comes_after_its_release_and_before_later_events():
    events = (
        Event(0.0, "press"),
        Event(0.01, "release"),
        Event(0.02, "move", x=5, y=5),
        Event(0.5, "press"),
        Event(0.51, "release"),
    )
    trace = Trace("t", "", None, 0.52, events)
    display = FakeDisplay()
    reads: list[str] = []

    def read() -> str:
        reads.append(display.sent[-1])
        return f"u{len(reads)}"

    injected = gui_latency.play(display, trace, (100, 100), read)  # type: ignore[arg-type]
    # The first read is due 0.4 s after the first release: after the move
    # at 0.02 s (sent on time), before the press at 0.5 s.
    assert reads == ["move 5,5", "release 1"]
    assert [u["after"] for u in injected.urls] == ["release 1", "release 2"]
    assert [u["url"] for u in injected.urls] == ["u1", "u2"]


def test_no_reads_without_a_reader():
    trace = Trace("t", "", None, 0.05, (Event(0.0, "press"), Event(0.01, "release")))
    injected = gui_latency.play(FakeDisplay(), trace, (100, 100))  # type: ignore[arg-type]
    assert injected.urls == []


def test_a_release_within_the_delay_moves_the_pending_read():
    events = (
        Event(0.0, "press"),
        Event(0.01, "release"),
        Event(0.1, "press"),
        Event(0.11, "release"),
    )
    trace = Trace("t", "", None, 0.12, events)
    injected = gui_latency.play(FakeDisplay(), trace, (100, 100), lambda: "u")  # type: ignore[arg-type]
    assert [u["after"] for u in injected.urls] == ["release 2"]


def test_the_start_line_has_the_first_frame_the_load_and_the_rss():
    start = {"load_s": 1.42, "first_frame_s": 0.15}
    memory = {"rss_mib": 850.5, "peak_rss_mib": 860.0}
    assert gui_latency.start_line(start, memory) == (
        "\nFirst frame 0.15 s and load 1.42 s after the start; "
        "RSS 850.5 MiB at the end, peak 860.0 MiB."
    )


def test_the_start_line_without_a_full_frame_says_n_a():
    start = {"load_s": 1.42, "first_frame_s": None}
    memory = {"rss_mib": 1.0, "peak_rss_mib": 2.0}
    line = gui_latency.start_line(start, memory)
    assert line is not None
    assert "First frame n/a and load 1.42 s" in line


def test_a_report_from_before_step_7_has_no_start_line():
    assert gui_latency.start_line(None, None) is None
    assert gui_latency.start_line({"load_s": 1.0, "first_frame_s": 0.1}, None) is None


def test_the_gui_environment_has_the_display_and_the_extra_log(monkeypatch):
    monkeypatch.setenv("WAYLAND_DISPLAY", "wayland-0")
    env = gui_latency.gui_environment(":99")
    assert env["DISPLAY"] == ":99"
    assert "WAYLAND_DISPLAY" not in env
    assert env["RUST_LOG"] == gui_latency.RUST_LOG
    extra = gui_latency.gui_environment(":99", "task-time=debug")
    assert extra["RUST_LOG"] == f"{gui_latency.RUST_LOG},task-time=debug"
