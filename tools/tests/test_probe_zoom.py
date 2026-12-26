"""The tools of the page zoom survey (M24 steps 1a and 1c): the `scale` of probe cases, the
`window` cases with their X steps, `compare --scale [--width-only]` and `reference --scale`."""

import argparse
import asyncio
import contextlib
import io
import json
import shutil
import tempfile
from pathlib import Path

import pytest
from PIL import Image

from swbtools import browser, cli, paths, probe_window, swb
from swbtools.compare import Options, output_dir, reference_path
from swbtools.probe import WINDOW_SKIPPED, attach_swb_values, ink_in, pixels_in, probe
from swbtools.probe_cases import ProbeError, parse_cases, parse_steps
from swbtools.probe_format import CaseResult, Row, SwbValue, format_json, format_text
from swbtools.probe_server import CaseServer
from swbtools.reference import effective, scaled_viewport, width_only_viewport
from swbtools.xinput import parse_keys

REPO = Path(__file__).resolve().parents[2]


def case_json(**keys) -> str:
    case = {"name": "a", "html": "<p>x", "measure": [{"js": "1"}]} | keys
    return json.dumps({"cases": [case]})


def file_json(case_keys=None, **keys) -> str:
    case = {"name": "a", "html": "<p>x", "measure": [{"js": "1"}]} | (case_keys or {})
    return json.dumps({"cases": [case], **keys})


# --- `scale` ---------------------------------------------------------------


def test_scale_defaults_to_one_and_comes_from_file_or_case():
    assert parse_cases(case_json())[0].scale == 1.0
    assert parse_cases(file_json(scale=1.25))[0].scale == 1.25
    assert parse_cases(file_json({"scale": 2}, scale=1.25))[0].scale == 2.0
    assert parse_cases(case_json(scale=8))[0].scale == 8.0
    assert parse_cases(case_json(scale=0.25))[0].scale == 0.25


@pytest.mark.parametrize("value", [0, -1, 8.01, 9, "2", True, None, [1], "NaN"])
def test_scale_must_be_a_number_above_0_and_at_most_8(value):
    with pytest.raises(ProbeError, match="scale must be a number above 0 and at most 8"):
        parse_cases(case_json(scale=value))


def test_scale_nan_and_infinity_are_not_valid():
    for text in ("NaN", "Infinity"):
        document = case_json().replace('"cases"', f'"scale": {text}, "cases"')
        with pytest.raises(ProbeError, match="scale"):
            parse_cases(document)


def test_the_limits_of_scale_are_swbs():
    assert swb.valid_scale(8) and swb.valid_scale(0.01)
    assert not swb.valid_scale(0) and not swb.valid_scale(8.5) and not swb.valid_scale(True)
    assert swb.scale_option(1) == [] and swb.scale_option(1.0) == []
    assert swb.scale_option(1.25) == ["--scale", "1.25"]
    assert swb.scale_option(2) == ["--scale", "2"]


def test_the_scale_argument_of_the_command_line():
    assert cli.scale_argument("1.25") == 1.25
    for bad in ("0", "-1", "9", "x", "nan", "inf"):
        with pytest.raises(argparse.ArgumentTypeError):
            cli.scale_argument(bad)


def test_pixels_and_ink_read_device_pixels():
    image = Image.new("RGB", (40, 40), (255, 255, 255))
    for x in range(10, 20):
        for y in range(10, 20):
            image.putpixel((x, y), (0, 0, 0))
    # At scale 1 nothing changes: the pixel at area + point.
    assert pixels_in(image, (5, 5, 20, 20), [[5, 5], [0, 0]]) == [(0, 0, 0), (255, 255, 255)]
    # At scale 2 the area (5, 5) starts at device pixel 10 and a point is 2 device pixels.
    area = (5, 5, 10, 10)
    assert pixels_in(image, area, [[0, 0], [4, 4], [5, 5]], 2.0) == [
        (0, 0, 0),
        (0, 0, 0),
        (255, 255, 255),
    ]
    ink, bbox = ink_in(image, (5, 5, 5, 5), 2.0)
    assert bbox == (0, 0, 10, 10) and ink == 100.0
    # Outside the image is white.
    assert pixels_in(image, area, [[100, 0], [-100, 0]], 2.0) == [(255, 255, 255)] * 2


# --- `window` and the X steps ----------------------------------------------


def window_case(**keys):
    return parse_cases(case_json(window=True, javascript=True, **keys))[0]


def test_a_window_case_needs_javascript_and_is_a_window_case():
    assert window_case().window
    assert not parse_cases(case_json())[0].window
    assert parse_cases(file_json(window=True, javascript=True))[0].window
    with pytest.raises(ProbeError, match="a window case needs javascript"):
        parse_cases(case_json(window=True))
    with pytest.raises(ProbeError, match="window must be true or false"):
        parse_cases(case_json(window=1, javascript=True))


X_STEPS = [
    {"xkey": "ctrl+equal"},
    {"xkey": "ctrl+shift+plus", "settle": 0},
    {"xkeydown": "ctrl+KP_Add"},
    {"xkeyup": "ctrl+KP_Add"},
    {"xwheel": -3, "at": [640, 400], "modifiers": ["ctrl", "shift"], "interval_ms": 10},
    {"xwheel": 1, "at": [0, 0]},
    {"xnumlock": False},
    {"goto": "about:blank"},
    {"reload": True},
    {"record": "1"},
    {"eval": "1"},
    {"wait": 10},
]


def test_the_x_steps_parse_in_a_window_case():
    assert window_case(steps=X_STEPS).steps == tuple(X_STEPS)


def test_xwheel_takes_at_most_the_100_notches_that_swb_takes():
    steps = [{"xwheel": 100, "at": [1, 1]}, {"xwheel": -100, "at": [1, 1]}]
    assert window_case(steps=steps).steps == tuple(steps)


@pytest.mark.parametrize(
    "step",
    [
        {"xkey": "ctrl+equal"},
        {"xkeydown": "ctrl"},
        {"xkeyup": "ctrl"},
        {"xwheel": 1, "at": [1, 1]},
        {"xnumlock": True},
        {"goto": "about:blank"},
        {"reload": True},
    ],
)
def test_the_x_steps_are_an_error_outside_a_window_case(step):
    kind = next(iter(step))
    with pytest.raises(ProbeError, match=f'{kind} needs "window": true'):
        parse_cases(case_json(javascript=True, steps=[step]))


@pytest.mark.parametrize(
    "step, message",
    [
        ({"xkey": ""}, "bad key combination"),
        ({"xkey": "ctrl++equal"}, "bad key combination"),
        ({"xkey": "ctrl+"}, "bad key combination"),
        ({"xkey": "ctrl-equal"}, "bad key combination"),
        ({"xkey": 5}, "bad key combination"),
        ({"xkey": "a", "settle": -1}, "settle is milliseconds"),
        ({"xkey": "a", "settle": True}, "settle is milliseconds"),
        ({"xkey": "a", "at": [1, 1]}, "at does not belong to xkey"),
        ({"xkeydown": "a", "settle": 5}, "settle does not belong to xkeydown"),
        ({"xwheel": 0, "at": [1, 1]}, "xwheel is a number of notches"),
        ({"xwheel": 101, "at": [1, 1]}, "xwheel is a number of notches"),
        ({"xwheel": 1.5, "at": [1, 1]}, "xwheel is a number of notches"),
        ({"xwheel": 1}, "xwheel needs at"),
        ({"xwheel": 1, "at": [-1, 1]}, "xwheel needs at"),
        ({"xwheel": 1, "at": [1]}, "xwheel needs at"),
        ({"xwheel": 1, "at": [1, 1], "modifiers": ["Control"]}, "xwheel modifiers are names of"),
        ({"xwheel": 1, "at": [1, 1], "interval_ms": 6000}, "interval_ms is milliseconds"),
        ({"xnumlock": 1}, "xnumlock is true or false"),
        ({"goto": ""}, "goto is a URL"),
        ({"reload": False}, "reload is true"),
        ({"xkey": "a", "xwheel": 1}, "an object with one key"),
    ],
)
def test_bad_x_steps(step, message):
    with pytest.raises(ProbeError, match=message):
        parse_steps([step], "case", window=True)


def test_x_step_options_stay_out_of_the_other_steps():
    with pytest.raises(ProbeError, match="belong to x steps"):
        parse_steps([{"click": "#a", "settle": 5}], "case")
    with pytest.raises(ProbeError, match="belong to x steps"):
        parse_steps([{"wheel": [0, 1], "at": [1, 1]}], "case", window=True)
    # The steps of the other cases are as before.
    assert parse_steps([{"click": "#a", "modifiers": ["Shift"]}], "case")


def test_a_fixture_belongs_to_a_window_case():
    case = parse_cases(
        json.dumps(
            {
                "cases": [
                    {
                        "name": "a",
                        "fixture": "senko-net",
                        "window": True,
                        "javascript": True,
                        "measure": [{"js": "1"}],
                    }
                ]
            }
        )
    )[0]
    assert case.fixture == "senko-net" and not case.fixture_js and case.html == ""
    bad = {"name": "a", "fixture": "senko-net", "measure": [{"js": "1"}]}
    with pytest.raises(ProbeError, match="fixture belongs to a window case"):
        parse_cases(json.dumps({"cases": [bad]}))
    for keys, message in (
        ({"fixture": "../x"}, "name of a fixture directory"),
        ({"fixture_js": True}, "fixture_js needs fixture"),
        ({"fixture": "x", "html": "<p>"}, "cannot be used together"),
    ):
        entry = {"name": "a", "measure": [{"js": "1"}], "window": True, "javascript": True, **keys}
        with pytest.raises(ProbeError, match=message):
            parse_cases(json.dumps({"cases": [entry]}))


# --- Keys ------------------------------------------------------------------


def test_key_combinations():
    assert parse_keys("ctrl+equal") == ["Control_L", "equal"]
    assert parse_keys("ctrl+shift+equal") == ["Control_L", "Shift_L", "equal"]
    assert parse_keys("Ctrl+KP_Add") == ["Control_L", "KP_Add"]
    assert parse_keys("alt+meta+x") == ["Alt_L", "Super_L", "x"]
    assert parse_keys("Control_L+KP_Insert") == ["Control_L", "KP_Insert"]
    assert parse_keys("0") == ["0"]
    for bad in ("", " ", "ctrl+", "+a", "a++b", "a-b", "a b", "ctrl+="):
        with pytest.raises(ValueError, match="bad key combination"):
            parse_keys(bad)


class FakeDisplay:
    """Records what the X input does."""

    def __init__(self):
        self.events = []

    def key_event(self, name, press):
        self.events.append(("key", name, press))

    def button(self, button, press):
        self.events.append(("button", button, press))

    def motion(self, x, y):
        self.events.append(("motion", x, y))

    def focus(self, window):
        self.events.append(("focus", window))

    def geometry(self, window):
        return (0, 0, 1280, 887)


def test_keys_are_pressed_in_order_and_released_in_reverse():
    display = FakeDisplay()
    xinput = probe_window.WindowInput(display, 7, 1.0)
    xinput.press("ctrl+shift+equal", True, True)
    assert display.events == [
        ("focus", 7),
        ("key", "Control_L", True),
        ("key", "Shift_L", True),
        ("key", "equal", True),
        ("key", "equal", False),
        ("key", "Shift_L", False),
        ("key", "Control_L", False),
    ]
    display.events.clear()
    xinput.press("ctrl+equal", True, False)
    xinput.press("ctrl+equal", False, True)
    assert [e for e in display.events if e[0] == "key"] == [
        ("key", "Control_L", True),
        ("key", "equal", True),
        ("key", "equal", False),
        ("key", "Control_L", False),
    ]


def test_the_wheel_moves_the_pointer_holds_modifiers_and_turns_notches():
    display = FakeDisplay()
    xinput = probe_window.WindowInput(display, 7, 2.0)
    xinput.set_origin((1280, 800), (1280, 800))
    assert xinput.origin == (-1280, 887 - 1600)
    xinput.origin = (10, 100)
    asyncio.run(xinput.wheel(-2, (5, 6), ["ctrl", "shift"], 0))
    assert display.events == [
        ("motion", 20, 112),
        ("key", "Control_L", True),
        ("key", "Shift_L", True),
        ("button", 4, True),
        ("button", 4, False),
        ("button", 4, True),
        ("button", 4, False),
        ("key", "Shift_L", False),
        ("key", "Control_L", False),
    ]
    display.events.clear()
    asyncio.run(xinput.wheel(1, (0, 0), [], 0))
    assert display.events[-2:] == [("button", 5, True), ("button", 5, False)]


# --- The window case's environment, placeholders and output ----------------------


def test_the_windowed_chromium_gets_the_private_display_only(monkeypatch):
    monkeypatch.setenv("WAYLAND_DISPLAY", "wayland-0")
    monkeypatch.setenv("WAYLAND_SOCKET", "3")
    monkeypatch.setenv("DISPLAY", ":0")
    env = probe_window.chromium_environment(":77", system_fonts=True, tmpdir=Path("/x/y"))
    assert env["DISPLAY"] == ":77"
    assert not [name for name in env if name.startswith("WAYLAND_")]
    assert env["XDG_SESSION_TYPE"] == "x11" and env["TMPDIR"] == "/x/y"


def test_the_windowed_chromium_command_line():
    plain = probe_window.chromium_arguments(1.0)
    assert "--ozone-platform=x11" in plain and "--mute-audio" in plain
    assert not [a for a in plain if "device-scale-factor" in a]
    assert "--force-device-scale-factor=2" in probe_window.chromium_arguments(2.0)
    assert "--force-device-scale-factor=1.25" in probe_window.chromium_arguments(1.25)
    assert not [a for a in plain if "--headless" in a]
    assert any(
        a.startswith("--host-resolver-rules") for a in probe_window.chromium_arguments(1, True)
    )


def test_placeholders_of_the_hosts(tmp_path):
    server = CaseServer(tmp_path)
    try:
        text = server.substitute("$ORIGIN $OTHER $LOCALHOST $LOCALHOST_OTHER $FOLDER", "case-3")
        main, other, local, local_other, folder = text.split(" ")
        assert main.startswith("http://127.0.0.1:") and other.startswith("http://127.0.0.1:")
        assert local == main.replace("127.0.0.1", "localhost")
        assert local_other == other.replace("127.0.0.1", "localhost")
        assert main != other and folder == "case-3"
    finally:
        server.close()


def test_the_case_substitution_reaches_page_resources_steps_and_queries(tmp_path):
    server = CaseServer(tmp_path)
    try:
        case = parse_cases(
            json.dumps(
                {
                    "cases": [
                        {
                            "name": "a",
                            "window": True,
                            "javascript": True,
                            "html": "<iframe src='$LOCALHOST/$FOLDER/f.html'>",
                            "resources": {"f.html": {"text": "$FILEDIR$OTHER"}},
                            "steps": [{"goto": "$FILEDIRf.html"}, {"eval": "'$ORIGIN'"}],
                            "measure": [{"js": "'$LOCALHOST_OTHER'"}, {"boxes": "#a"}],
                        }
                    ]
                }
            )
        )[0]
        done = probe_window.substitute_case(
            case,
            lambda text: probe_window.substitute_text(text, server, "case-1", "file:///x/"),
        )
        assert done.html == f"<iframe src='{server.localhost_origin}/case-1/f.html'>"
        assert done.resources[0].text == f"file:///x/{server.other_origin}"
        assert done.steps[0] == {"goto": "file:///x/f.html"}
        assert done.steps[1] == {"eval": f"'{server.origin}'"}
        assert done.queries[0].target == f"'{server.localhost_other_origin}'"
        assert done.queries[1].target == "#a"
    finally:
        server.close()


def test_a_skipped_window_case_is_a_line_not_a_failure():
    result = CaseResult("z", (1280, 800), [Row("record", "#1 x", {"value": [1, 2]})])
    result.swb_skipped = WINDOW_SKIPPED
    text = format_text([result])
    assert text.splitlines() == [
        "z  record  #1 x  [1, 2]",
        f"z  swb    {WINDOW_SKIPPED}",
    ]
    assert json.loads(format_json([result]))["cases"][0]["swb_skipped"] == WINDOW_SKIPPED
    assert "swb_skipped" not in json.loads(format_json([CaseResult("y", (1, 1))]))["cases"][0]


# --- compare and reference at a scale ---------------------------------------


def test_the_viewport_of_a_scale_is_the_window_times_its_inverse():
    assert scaled_viewport((1280, 800), 1) == (1280, 800)
    assert scaled_viewport((1280, 800), 1.25) == (1024, 640)
    # Single precision: the width times 1 / scale, not the nearest value (853.333374 for 1280
    # at 1.5, which makes `25vw` = 213.3334 and the 320w candidate not enough; M24 step 4b).
    assert [round(v, 4) for v in scaled_viewport((1280, 800), 1.1)] == [1163.6364, 727.2727]
    assert scaled_viewport((1280, 800), 1.5) == (853.3333740234375, 533.3333740234375)
    assert scaled_viewport((1280, 800), 2) == (640, 400)
    assert [round(v, 4) for v in scaled_viewport((1280, 800), 0.9)] == [1422.2223, 888.8889]
    assert scaled_viewport((1280, 800), 8) == (160, 100)
    assert scaled_viewport((3, 3), 8) == (1, 1)


def test_the_width_only_viewport_is_whole_css_px_at_scale_1():
    assert width_only_viewport((1280, 800), 1.1) == (1164, 727)
    assert width_only_viewport((1280, 800), 1.5) == (853, 533)
    assert width_only_viewport((1280, 800), 0.5) == (2560, 1600)
    assert width_only_viewport((3, 3), 8) == (1, 1)
    assert effective((1280, 800), 1.5, False) == ((1280, 800), 1.5)
    assert effective((1280, 800), 1.5, True) == ((853, 533), 1.0)
    assert effective((1280, 800), 1, False) == ((1280, 800), 1)


def test_a_fractional_size_is_written_for_swb_to_4_decimals():
    assert swb.size_text(1280) == "1280" and swb.size_text(1280.0) == "1280"
    assert swb.size_text(1163.6364) == "1163.6364"
    assert swb.size_text(727.2) == "727.2"
    assert swb.size_text(853.3333) == "853.3333"
    # A single-precision value that 4 decimals do not give back is written with more.
    assert swb.size_text(853.3333740234375) == "853.3334"
    assert swb.size_text(1163.6407470703125) == "1163.6407"


@pytest.mark.parametrize("name", ["zoom-scale.json", "zoom-images.json", "zoom-chromium.json"])
def test_the_case_files_of_the_zoom_survey_parse(name):
    cases = parse_cases((REPO / "tools" / "probes" / name).read_text(encoding="utf-8"))
    assert len(cases) >= 20 and len({case.name for case in cases}) == len(cases)
    if name != "zoom-chromium.json":
        assert any(case.scale != 1 for case in cases) and not any(case.window for case in cases)


def test_the_launch_switches_of_a_real_scale():
    assert browser.scale_arguments((1280, 800), 1) == []
    assert browser.scale_arguments((1280, 800), 1.5) == [
        "--force-device-scale-factor=1.5",
        "--window-size=853,533",
    ]
    # The window is the largest whole CSS size that does not pass the device size, so that
    # Chromium's layout viewport is the fractional `window / scale`.
    assert browser.window_css_size((1280, 800), 1.1) == (1163, 727)
    assert browser.window_css_size((1280, 800), 0.666667) == (1919, 1199)
    assert browser.window_css_size((1280, 800), 0.9) == (1422, 888)
    assert browser.window_css_size((1280, 800), 2) == (640, 400)
    assert browser.window_css_size((1280, 800), 0.5) == (2560, 1600)
    assert browser.window_css_size((8, 8), 8) == (1, 1)


@pytest.mark.parametrize("scale", [3, 2.25, 6])
def test_a_window_that_no_headless_size_gives_is_an_error(scale):
    # 1280 / 3: 426 CSS px are 1278 device px, so Chromium would lay out 426 CSS px where a
    # zoomed 1280 px window has 426.67, and swb would get another width.
    with pytest.raises(ValueError, match="cannot be 1280 x 800 device px"):
        browser.window_css_size((1280, 800), scale)


def test_a_viewport_step_is_an_error_in_a_case_with_a_scale():
    steps = [{"viewport": [500, 400]}]
    with pytest.raises(ProbeError, match="viewport step does not work in a case with a scale"):
        parse_cases(case_json(javascript=True, scale=1.5, steps=steps))
    assert parse_cases(case_json(javascript=True, steps=steps))[0].steps


def _png(size, color=(0, 0, 255)) -> bytes:
    buffer = io.BytesIO()
    Image.new("RGB", size, color).save(buffer, format="PNG")
    return buffer.getvalue()


def test_a_screenshot_one_or_two_px_short_is_padded_to_the_window():
    padded = Image.open(io.BytesIO(browser.pad_png(_png((1279, 799)), (1280, 800))))
    assert padded.size == (1280, 800)
    assert padded.getpixel((1279, 799)) == (0, 0, 255)
    same = _png((1280, 800))
    assert browser.pad_png(same, (1280, 800)) == same
    far = _png((1200, 800))
    assert browser.pad_png(far, (1280, 800)) == far  # not a rounding: left alone
    big = _png((1281, 800))
    assert browser.pad_png(big, (1280, 800)) == big


def test_the_paths_of_scale_1_are_the_paths_of_before():
    assert paths.scale_suffix(1) == "" and paths.scale_suffix(1.0) == ""
    assert output_dir("a") == paths.out_dir() / "compare" / "a"
    assert output_dir("a", scale=1.0) == paths.out_dir() / "compare" / "a"
    assert output_dir("a", True) == paths.out_dir() / "compare" / "js-a"
    assert reference_path("a") == paths.fixture_dir("a") / "reference"
    assert reference_path("a", True) == paths.out_dir() / "js-reference" / "a"
    assert paths.js_reference_dir("a") == paths.out_dir() / "js-reference" / "a"


def test_the_paths_of_another_scale_are_kept_apart():
    assert paths.scale_suffix(1.25) == "-x1.25" and paths.scale_suffix(0.67) == "-x0.67"
    assert paths.scale_suffix(2) == "-x2"
    assert output_dir("a", scale=1.25) == paths.out_dir() / "compare" / "a-x1.25"
    assert output_dir("a", True, 1.25) == paths.out_dir() / "compare" / "js-a-x1.25"
    assert reference_path("a", scale=1.25) == paths.out_dir() / "reference-x1.25" / "a"
    assert reference_path("a", True, 0.67) == paths.out_dir() / "js-reference-x0.67" / "a"
    assert paths.scaled_reference_dir("a", 2) == paths.out_dir() / "reference-x2" / "a"
    with pytest.raises(ValueError, match="invalid fixture name"):
        paths.scaled_reference_dir("../a", 2)


def test_the_paths_of_a_width_only_run_are_kept_apart():
    assert paths.scale_suffix(1.25, True) == "-w1.25" and paths.scale_suffix(1, True) == ""
    out = paths.out_dir()
    assert output_dir("a", scale=1.25, width_only=True) == out / "compare" / "a-w1.25"
    assert output_dir("a", True, 2, True) == out / "compare" / "js-a-w2"
    assert reference_path("a", scale=1.25, width_only=True) == out / "reference-w1.25" / "a"
    assert reference_path("a", True, 0.5, True) == out / "js-reference-w0.5" / "a"
    assert paths.js_reference_dir("a", 2, True) == out / "js-reference-w2" / "a"
    assert paths.scaled_reference_dir("a", 2, True) == out / "reference-w2" / "a"


def test_the_replay_command_line_at_scale_1_is_the_old_one():
    binary, fixture, out = Path("swb"), Path("fx"), Path("o")
    old = [
        "swb",
        "--headless",
        "--replay",
        "fx",
        "--test-fonts",
        "--size",
        "1280x800",
        "--animations",
        "off",
        "--dump-boxes",
        "o/b.json",
        "--screenshot",
        "o/s.png",
        "--js",
        "http://x/",
    ]
    command = swb.replay_command(
        binary, fixture, "http://x/", (1280, 800), out / "b.json", out / "s.png", ["--js"]
    )
    assert command == old
    assert command == swb.replay_command(
        binary, fixture, "http://x/", (1280, 800), out / "b.json", out / "s.png", ["--js"], 1.0
    )
    assert swb.full_page_command(binary, fixture, "u", (1280, 800), out / "f.png") == [
        "swb",
        "--headless",
        "--replay",
        "fx",
        "--test-fonts",
        "--size",
        "1280x800",
        "--animations",
        "off",
        "--full-page",
        "--screenshot",
        "o/f.png",
        "u",
    ]


def test_the_replay_command_line_at_another_scale():
    command = swb.replay_command(
        Path("swb"), Path("fx"), "u", (1024, 640), Path("b"), Path("s"), None, 1.25
    )
    assert command[:9] == [
        "swb",
        "--headless",
        "--replay",
        "fx",
        "--test-fonts",
        "--size",
        "1024x640",
        "--scale",
        "1.25",
    ]
    full = swb.full_page_command(Path("swb"), Path("fx"), "u", (640, 400), Path("f"), 2)
    assert full[full.index("--size") : full.index("--size") + 4] == [
        "--size",
        "640x400",
        "--scale",
        "2",
    ]


def test_compare_and_reference_take_scale():
    parser = cli.build_parser()
    assert parser.parse_args(["compare", "a"]).scale == 1.0
    assert Options().scale == 1.0
    args = parser.parse_args(["compare", "--all", "--scale", "1.25", "--full-page", "--js"])
    assert args.scale == 1.25 and args.full_page and args.js
    args = parser.parse_args(["reference", "--js", "--scale", "0.67", "a"])
    assert args.scale == 0.67 and args.js and not args.width_only
    args = parser.parse_args(["compare", "--scale", "1.5", "--width-only", "a"])
    assert args.width_only and Options().width_only is False
    with pytest.raises(SystemExit):
        parser.parse_args(["compare", "--scale", "9", "a"])


def test_compare_refuses_scale_with_click_full_page_and_update_scores(caplog):
    parser = cli.build_parser()
    for extra in (["--click", "a"], ["--full-page"], ["--update-scores"]):
        args = parser.parse_args(["compare", "--scale", "2", "--no-run", "x", *extra])
        assert cli.cmd_compare(args) == 2
    assert "--scale does not work with --click, --full-page or --update-scores" in caplog.text


def test_width_only_needs_a_scale(caplog):
    parser = cli.build_parser()
    args = parser.parse_args(["compare", "--no-run", "--width-only", "x"])
    assert cli.cmd_compare(args) == 2
    args = parser.parse_args(["reference", "--width-only", "x"])
    assert cli.cmd_reference(args) == 2
    assert "--width-only needs --scale other than 1" in caplog.text


# --- Chromium and Xvfb ---------------------------------------------------------


def _can_run_windows() -> bool:
    return shutil.which("Xvfb") is not None


def test_a_scale_case_runs_in_a_chromium_with_a_real_scale(chromium, tmp_path):
    """The real device scale factor (not DevTools' emulation): a 1 px border is 1 device px
    (0.667 CSS px at 1.5, as under a browser zoom), the CSS viewport is `window / scale`, and
    the screenshot of the viewport has the window's size also where Playwright's would not."""
    document = {
        "viewport": [1280, 800],
        "javascript": True,
        "cases": [
            {
                "name": "real-1.5",
                "scale": 1.5,
                "html": "<!DOCTYPE html><body style='margin:8px'>"
                "<div id=b style='border:1px solid #000;width:300px;height:30px'></div>",
                "measure": [
                    {"boxes": "#b"},
                    {"js": "[devicePixelRatio, innerWidth, innerHeight]"},
                    {"js": "getComputedStyle(document.querySelector('#b')).borderTopWidth"},
                ],
            },
            {
                "name": "real-0.9",
                "scale": 0.9,
                "html": "<!DOCTYPE html><body style='margin:0'>",
                "measure": [{"js": "document.documentElement.getBoundingClientRect().width"}],
            },
        ],
    }
    path = tmp_path / "scale.json"
    path.write_text(json.dumps(document))
    status, text = run_probe_json(path)
    assert status == 0
    first, second = json.loads(text)["cases"]
    rows = first["results"]
    assert rows[0]["rect"] == [8.0, 8.0, 301.33, 31.33]
    assert abs(rows[1]["value"][0] - 1.5) < 1e-6 and rows[1]["value"][1:] == [853, 533]
    assert rows[2]["value"] == "0.666667px"
    assert abs(second["results"][0]["value"] - 1422.222) < 0.01


def test_the_screenshot_of_a_scaled_viewport_has_the_window_size(chromium):
    async def shoot(scale: float) -> tuple[int, int]:
        async with browser.session((1280, 800), scale=scale) as (_, _, page):
            await page.set_content("<body style='margin:0;background:#00f'>")
            png = await browser.viewport_png(page, (1280, 800), scale)
        return Image.open(io.BytesIO(png)).size

    for scale in (0.5, 0.666667, 0.9, 1.1, 1.5, 2):
        assert asyncio.run(shoot(scale)) == (1280, 800), scale


@pytest.mark.skipif(not _can_run_windows(), reason="Xvfb is not installed")
def test_a_window_case_zooms_with_chromiums_own_keys(chromium, tmp_path):
    document = {
        "viewport": [800, 500],
        "javascript": True,
        "window": True,
        "cases": [
            {
                "name": "keys",
                "html": "<!DOCTYPE html><body style='margin:0'><script>"
                "window.__k=[];addEventListener('keydown',e=>__k.push(e.key));</script>",
                "steps": [
                    {"record": "[devicePixelRatio, innerWidth, innerHeight]"},
                    {"xkey": "ctrl+equal"},
                    {"record": "[devicePixelRatio, innerWidth]"},
                    {"xwheel": 2, "at": [400, 250], "modifiers": ["ctrl"], "settle": 300},
                    {"record": "[devicePixelRatio, innerWidth]"},
                    {"xkey": "ctrl+0"},
                    {"record": "[devicePixelRatio, innerWidth]"},
                ],
                "measure": [{"js": "__k.join(',')"}],
            }
        ],
    }
    path = tmp_path / "zoom.json"
    path.write_text(json.dumps(document))
    buffer = io.StringIO()
    with contextlib.redirect_stdout(buffer):
        status = probe([path], [], None, 1.0, True)
    assert status == 0
    rows = json.loads(buffer.getvalue())["cases"][0]["results"]
    values = [row["value"] for row in rows]
    assert values[0] == [1, 800, 500]
    assert abs(values[1][0] - 1.1) < 1e-6 and values[1][1] == 727
    # Two notches down: 110 % to 100 % to 90 %.
    assert abs(values[2][0] - 0.9) < 1e-6
    assert values[3] == [1, 800]
    assert "Control" in values[4] and "=" in values[4]


def run_probe_json(path, swb_binary=None):
    buffer = io.StringIO()
    with contextlib.redirect_stdout(buffer):
        status = probe([path], [], swb_binary, 1.0, swb_binary is None)
    return status, buffer.getvalue()


@pytest.mark.skipif(not _can_run_windows(), reason="Xvfb is not installed")
def test_a_window_case_reads_device_pixels_under_a_zoom(chromium, tmp_path):
    """Playwright's own screenshot is cropped under a browser zoom; the window case reads the
    screen (150 %: the 50 px box is 75 device pixels)."""
    document = {
        "viewport": [800, 500],
        "javascript": True,
        "window": True,
        "cases": [
            {
                "name": "pixels",
                "html": "<!DOCTYPE html><body style='margin:0;background:#fff'>"
                "<div id=b style='position:absolute;left:100px;top:100px;width:50px;"
                "height:50px;background:#f00'></div>",
                "steps": [{"xkey": "ctrl+equal"}] * 3,
                "measure": [
                    {"pixels": "#b", "points": [[0, 0], [-1, -1], [49, 49], [50, 50]]},
                    {"ink": "#b"},
                    {"js": "devicePixelRatio"},
                ],
            }
        ],
    }
    path = tmp_path / "pixels.json"
    path.write_text(json.dumps(document))
    status, text = run_probe_json(path)
    assert status == 0
    rows = json.loads(text)["cases"][0]["results"]
    red, white = [255, 0, 0], [255, 255, 255]
    assert rows[0]["pixels"] == [red, white, red, white]
    assert rows[1]["bbox"] == [0, 0, 75, 75]
    assert rows[2]["value"] == 1.5


@pytest.mark.skipif(not _can_run_windows(), reason="Xvfb is not installed")
def test_a_window_case_with_a_fixture_is_skipped_with_swb_and_counted(chromium, tmp_path, capsys):
    document = {
        "viewport": [800, 500],
        "javascript": True,
        "cases": [
            {
                "name": "w",
                "window": True,
                "fixture": "senko-net",
                "measure": [{"js": "devicePixelRatio"}],
            }
        ],
    }
    path = tmp_path / "skip.json"
    path.write_text(json.dumps(document))
    # The binary is never started for a window case with a fixture.
    status = probe([path], [], tmp_path / "no-swb", 1.0, False)
    out = capsys.readouterr().out
    assert status == 0
    assert f"w  swb    {WINDOW_SKIPPED}" in out
    assert out.splitlines()[-1] == "swb: 1 window case(s) skipped"


def test_swb_answers_go_to_the_record_rows_and_then_the_js_rows():
    result = CaseResult(
        "z",
        (1280, 800),
        [
            Row("js", "__log", {"value": [1]}),
            Row("record", "#1 a", {"value": [1.5, 2]}),
            Row("record", "#2 b", {"value": "x"}),
        ],
    )
    # swb prints the answers of its `record` steps while it runs the steps, and the `--eval`
    # answers at the end.
    answers = ['{"value": [1.5, 2]}', '{"value": "y"}', '{"value": [1]}']
    attach_swb_values(result, answers)
    js, first, second = result.rows
    assert first.swb_value == SwbValue("[1.5, 2]", outside=False)
    assert second.swb_value == SwbValue('"y"', outside=True)
    assert js.swb_value == SwbValue("[1]", outside=False)
    with pytest.raises(ProbeError, match="3 record steps and --eval"):
        attach_swb_values(result, answers[:2])


@pytest.mark.skipif(not _can_run_windows(), reason="Xvfb is not installed")
def test_num_lock_and_modifier_state_on_a_private_display():
    from swbtools.gui_latency import start_xvfb, stop
    from swbtools.xinput import XDisplay

    xvfb, name = start_xvfb()
    try:
        with XDisplay(name) as display:
            assert not display.num_lock()
            display.set_num_lock(True)
            assert display.num_lock()
            display.set_num_lock(True)
            display.set_num_lock(False)
            assert not display.num_lock() and display.modifier_state() == 0
    finally:
        stop(xvfb)


def test_the_profile_directory_of_a_windowed_chromium_has_a_short_path(monkeypatch, tmp_path):
    """A headed Chromium exits at start when its socket path is too long: a worktree's `tmp/`
    is, so the profile goes to `~/.cache` then."""
    long_base = tmp_path / ("x" * 90)
    long_base.mkdir()
    monkeypatch.setattr(tempfile, "tempdir", str(long_base))
    monkeypatch.setenv("HOME", str(tmp_path / "home"))
    monkeypatch.setattr(Path, "home", classmethod(lambda cls: tmp_path / "home"))
    profile = probe_window.short_profile_dir()
    assert profile.parent == tmp_path / "home" / ".cache"
    monkeypatch.setattr(tempfile, "tempdir", str(tmp_path / "t"))
    monkeypatch.setattr(probe_window, "PROFILE_PATH_LIMIT", 10_000)
    (tmp_path / "t").mkdir()
    assert probe_window.short_profile_dir().parent == tmp_path / "t"
