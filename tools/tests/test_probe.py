"""Tests of `swbtools probe`: the case file format, the output, the
comparison with swb (synthetic dumps), and the example file in Chromium (and
swb, if its release binary exists)."""

import asyncio
import io
import json
from pathlib import Path

import pytest
from PIL import Image

from swbtools import paths, swb
from swbtools.boxes import BoxDump, Element
from swbtools.browser import in_chromium
from swbtools.cli import build_parser
from swbtools.probe import (
    _probe_all,
    any_error,
    any_outside,
    attach_swb,
    compare_box,
    compare_ink,
    compare_pixels,
    eval_arguments,
    first_line,
    ink_of,
    pixels_in,
    probe,
)
from swbtools.probe_cases import (
    Case,
    ProbeError,
    Query,
    Resource,
    parse_cases,
    read_cases,
    select_cases,
)
from swbtools.probe_format import CaseResult, Row, SwbBox, format_json, format_row, format_text

EXAMPLE = paths.repo_root() / "tools" / "probes" / "example.json"


def case_json(**overrides):
    case = {"name": "a", "html": "<p>x", "measure": [{"boxes": "p"}]}
    case.update(overrides)
    return json.dumps({"cases": [case]})


def test_first_line_of_an_error_message():
    assert first_line(RuntimeError("boom\nmore")) == "boom"
    assert first_line(RuntimeError("  spaced  ")) == "spaced"
    assert first_line(RuntimeError("")) == "failed"
    assert first_line(RuntimeError(" \n"), "RuntimeError") == "RuntimeError"


# --- Parsing ---------------------------------------------------------------


def test_parse_all_query_kinds_and_viewports():
    text = json.dumps(
        {
            "viewport": [500, 400],
            "cases": [
                {
                    "name": "one",
                    "html": "<p>x",
                    "measure": [
                        {"boxes": "p"},
                        {"rects": "p"},
                        {"style": "p", "props": ["width"]},
                        {"js": "1 + 1"},
                    ],
                },
                {"name": "two", "html": "", "viewport": [100, 200], "measure": [{"js": "2"}]},
            ],
        }
    )
    one, two = parse_cases(text)
    assert one.viewport == (500, 400)
    assert two.viewport == (100, 200)
    assert one.queries == (
        Query("boxes", "p"),
        Query("rects", "p"),
        Query("style", "p", ("width",)),
        Query("js", "1 + 1"),
    )


def test_default_viewport():
    assert parse_cases(case_json())[0].viewport == (800, 600)


@pytest.mark.parametrize(
    ("text", "message"),
    [
        ("{", "not valid JSON"),
        ("[]", '"cases" list'),
        (case_json(name=""), "missing name"),
        (json.dumps({"cases": [{"html": "", "measure": [{"js": "1"}]}]}), "case 1: missing name"),
        (case_json(html=3), "html must be a string"),
        (case_json(measure=[]), "measure must be a non-empty list"),
        (case_json(measure=[{"colors": "p"}]), "exactly one query kind"),
        (case_json(measure=[{"boxes": "p", "js": "1"}]), "exactly one query kind"),
        (case_json(measure=[{"boxes": "p", "props": ["x"]}]), "props belongs to style"),
        (case_json(measure=[{"boxes": "p", "extra": 1}]), "unknown key 'extra'"),
        (case_json(measure=[{"style": "p"}]), "style needs props"),
        (case_json(measure=[{"boxes": ""}]), "non-empty string"),
        (case_json(viewport=[0, 5]), "viewport must be"),
        (case_json(viewport="800x600"), "viewport must be"),
        (case_json(files=["a.ttf"]), "files must be an object"),
        (case_json(files={"sub/a.ttf": "x"}), "plain file name"),
        (case_json(files={"a.ttf": 3}), "must be a path"),
    ],
)
def test_bad_case_files(text, message):
    with pytest.raises(ProbeError, match=message):
        parse_cases(text, "f.json")


def test_files_resolve_against_the_repository():
    (case,) = parse_cases(case_json(files={"a.ttf": "fixtures/fonts/DejaVuSans.ttf", "b": "/x/b"}))
    assert case.files == (
        ("a.ttf", paths.repo_root() / "fixtures/fonts/DejaVuSans.ttf"),
        ("b", Path("/x/b")),
    )
    assert parse_cases(case_json())[0].files == ()


def test_html_file_and_edits_make_the_document(tmp_path):
    page = tmp_path / "page.html"
    page.write_text("<body><p>a</p><p>b</p></body>", encoding="utf-8")
    measure = [{"js": "1"}]
    text = json.dumps(
        {
            "html_file": str(page),
            "html_replace": [["<body>", "<body><i>"]],
            "cases": [
                {"name": "file", "measure": measure},
                {"name": "more", "html_replace": [["<p>a", "<p>A"]], "measure": measure},
                {"name": "other", "html": "<u>", "measure": measure},
            ],
        }
    )
    file, more, other = parse_cases(text)
    assert file.html == "<body><i><p>a</p><p>b</p></body>"
    assert more.html == "<body><i><p>A</p><p>b</p></body>"
    assert other.html == "<u>"


@pytest.mark.parametrize(
    ("overrides", "message"),
    [
        ({"html_replace": [["x", "y"]]}, "html_replace needs an html_file"),
        ({"html": "<p>", "html_file": "x.html"}, "cannot be used together"),
        ({"html_file": 3}, "html_file must be a path"),
        ({"html_replace": [["", "y"]]}, "html_replace must be a list"),
        ({"html_replace": [["a"]]}, "html_replace must be a list"),
    ],
)
def test_bad_html_file_keys(tmp_path, overrides, message):
    page = tmp_path / "page.html"
    page.write_text("<p>a</p><p>b</p>", encoding="utf-8")
    case = {"name": "a", "measure": [{"js": "1"}]}
    case.update(overrides)
    data = {"cases": [case]}
    if overrides.get("html_file") == "x.html":
        data["html_file"] = str(page)
    with pytest.raises(ProbeError, match=message):
        parse_cases(json.dumps(data))


def test_html_replace_text_must_occur_once(tmp_path):
    page = tmp_path / "page.html"
    page.write_text("<p>a</p><p>b</p>", encoding="utf-8")
    for old, count in (("<p>", 2), ("<u>", 0)):
        data = {
            "html_file": str(page),
            "html_replace": [[old, "x"]],
            "cases": [{"name": "a", "measure": [{"js": "1"}]}],
        }
        with pytest.raises(ProbeError, match=f"occurs {count} times"):
            parse_cases(json.dumps(data))
    data = {
        "html_file": str(tmp_path / "missing.html"),
        "cases": [{"name": "a", "measure": [{"js": "1"}]}],
    }
    with pytest.raises(ProbeError, match="cannot read"):
        parse_cases(json.dumps(data))


def test_html_file_must_be_utf8(tmp_path):
    page = tmp_path / "page.html"
    page.write_bytes(b"<p>\xff\xfe</p>")
    data = {"html_file": str(page), "cases": [{"name": "a", "measure": [{"js": "1"}]}]}
    with pytest.raises(ProbeError, match="is not UTF-8"):
        parse_cases(json.dumps(data))


def test_file_page_is_checked_when_every_case_has_html(tmp_path):
    page = tmp_path / "page.html"
    page.write_text("<p>a</p>", encoding="utf-8")
    case = {"name": "a", "html": "<u>", "measure": [{"js": "1"}]}
    data = {"html_file": str(page), "html_replace": [["<b>", "x"]], "cases": [case]}
    with pytest.raises(ProbeError, match="file: html_replace text '<b>' occurs 0 times"):
        parse_cases(json.dumps(data))
    data["html_file"] = str(tmp_path / "missing.html")
    data["html_replace"] = []
    with pytest.raises(ProbeError, match="cannot read"):
        parse_cases(json.dumps(data))


def test_ink_of_a_screenshot():
    image = Image.new("RGB", (6, 4), "white")
    image.putpixel((1, 2), (0, 0, 0))
    image.putpixel((4, 1), (255, 255, 255))
    image.putpixel((3, 3), (128, 128, 128))
    buffer = io.BytesIO()
    image.save(buffer, "PNG")
    assert ink_of(buffer.getvalue()) == (1.5, (1, 2, 3, 2))
    blank = io.BytesIO()
    Image.new("RGB", (2, 2), "white").save(blank, "PNG")
    assert ink_of(blank.getvalue()) == (0.0, None)


def test_error_names_the_file_and_the_case():
    with pytest.raises(ProbeError, match=r"f\.json: case 'a', measure 1: .*exactly one"):
        parse_cases(case_json(measure=[{"nope": 1}]), "f.json")


def test_duplicate_case_names():
    case = {"name": "a", "html": "", "measure": [{"js": "1"}]}
    with pytest.raises(ProbeError, match="duplicate case name 'a'"):
        parse_cases(json.dumps({"cases": [case, case]}))


def test_read_missing_file(tmp_path):
    with pytest.raises(ProbeError, match="cannot read"):
        read_cases(tmp_path / "missing.json")


def test_example_file_is_valid():
    names = [case.name for case in read_cases(EXAMPLE)]
    assert names == ["bfc-next-to-float", "inline-split-over-two-lines", "computed-line-height"]


def test_select_cases():
    cases = parse_cases(
        json.dumps(
            {"cases": [{"name": n, "html": "", "measure": [{"js": "1"}]} for n in ("a", "b", "c")]}
        )
    )
    assert [c.name for c in select_cases(cases, [])] == ["a", "b", "c"]
    assert [c.name for c in select_cases(cases, ["c", "a"])] == ["a", "c"]
    with pytest.raises(ProbeError, match="unknown case 'z'"):
        select_cases(cases, ["z"])


def test_now_key_of_file_and_case():
    text = json.dumps(
        {
            "now": "2026-06-21T12:00:00+02:00",
            "cases": [
                {"name": "a", "html": "", "measure": [{"js": "1"}]},
                {"name": "b", "html": "", "measure": [{"js": "1"}], "now": "2026-01-01T00:00:00Z"},
            ],
        }
    )
    a, b = parse_cases(text)
    assert a.now is not None
    assert int(a.now.timestamp()) == 1782036000
    assert b.now is not None
    assert int(b.now.timestamp()) == 1767225600
    assert parse_cases(case_json())[0].now is None


def test_now_frozen_needs_now():
    assert parse_cases(case_json(now="2026-01-01T00:00:00Z", now_frozen=True))[0].now_frozen
    assert not parse_cases(case_json(now="2026-01-01T00:00:00Z"))[0].now_frozen
    with pytest.raises(ProbeError, match="now_frozen needs now"):
        parse_cases(case_json(now_frozen=True))


@pytest.mark.parametrize("value", ["2026-06-21T12:00:00", "yesterday", 5])
def test_now_key_must_be_a_time_with_an_offset(value):
    with pytest.raises(ProbeError, match="now"):
        parse_cases(case_json(now=value))


def test_cli_parses_swb_forms():
    parser = build_parser()
    assert not parser.parse_args(["probe", "f.json"]).with_swb
    args = parser.parse_args(["probe", "--with-swb", "f.json", "--swb", "bin"])
    assert args.with_swb
    assert args.swb == Path("bin")
    assert args.files == [Path("f.json")]
    args = parser.parse_args(["probe", "f.json", "--case", "a", "--case", "b", "--tolerance", "2"])
    assert args.case == ["a", "b"]
    assert args.tolerance == 2.0


# --- Output ----------------------------------------------------------------


def box_row(label="#a > p[1]", rect=(8.0, 8.0, 300.0, 18.0), tag="p", index=5):
    return Row("boxes", label, {"tag": tag, "index": index, "rect": rect})


def test_format_chromium_rows():
    assert format_row("c", box_row()) == ["c  boxes  #a > p[1]  x=8 y=8 w=300 h=18"]
    rects = Row("rects", "span.x[1]#2", {"rect": (0.0, 21.5, 144.95, 17.0)})
    assert format_row("c", rects) == ["c  rects  span.x[1]#2  x=0 y=21.5 w=144.95 h=17"]
    assert format_row("c", Row("boxes", "p[1]", {"tag": "p", "index": 1, "rect": None})) == [
        "c  boxes  p[1]  no box"
    ]
    style = Row("style", "#a[1]", {"style": {"width": "10px", "line-height": "normal"}})
    assert format_row("c", style) == ["c  style  #a[1]  width=10px line-height=normal"]
    js = Row("js", "document.title", {"value": {"a": [1, "é"]}})
    assert format_row("c", js) == ['c  js     document.title  {"a": [1, "é"]}']
    nothing = Row("boxes", "p", {"matched": False, "rect": None})
    assert format_row("c", nothing) == ["c  boxes  p  no match"]
    error = Row("js", "(", {"error": "SyntaxError"})
    assert format_row("c", error) == ["c  js     (  error: SyntaxError"]


def test_format_swb_rows():
    row = box_row()
    row.swb = SwbBox("ok", rect=(8.0, 8.0, 300.5, 18.0), delta=(0.0, 0.0, 0.5, 0.0))
    assert format_row("c", row)[1] == (
        "c  swb    #a > p[1]  x=8 y=8 w=300.5 h=18  dx=0 dy=0 dw=0.5 dh=0"
    )
    row.swb = SwbBox("ok", rect=(8.0, 8.0, 310.0, 18.0), delta=(0.0, 0.0, 10.0, 0.0), outside=True)
    assert format_row("c", row)[1].endswith("dw=10 dh=0  !")
    row.swb = SwbBox("tag-mismatch", tag="div", outside=True)
    assert format_row("c", row)[1] == "c  swb    #a > p[1]  tag differs at index 5: swb has <div>"
    row.swb = SwbBox("missing", outside=True)
    assert "no element at index 5" in format_row("c", row)[1]


def test_format_json_has_the_same_data():
    row = box_row()
    row.swb = SwbBox("ok", rect=(8.0, 8.0, 301.0, 18.0), delta=(0.0, 0.0, 1.0, 0.0))
    result = CaseResult("c", (800, 600), [row, Row("js", "1", {"value": 1})])
    data = json.loads(format_json([result]))
    first, second = data["cases"][0]["results"]
    assert data["cases"][0]["viewport"] == [800, 600]
    assert first["label"] == "#a > p[1]"
    assert first["rect"] == [8.0, 8.0, 300.0, 18.0]
    assert first["swb"]["delta"] == [0.0, 0.0, 1.0, 0.0]
    assert second == {"kind": "js", "label": "1", "value": 1}
    assert format_text([result]).count("\n") == 2


def test_format_json_compact_is_one_line_with_the_same_data():
    result = CaseResult("c", (800, 600), [box_row(), Row("js", "1", {"value": 1})])
    compact = format_json([result], compact=True)
    assert "\n" not in compact
    assert ": " not in compact
    assert json.loads(compact) == json.loads(format_json([result]))


# --- Comparison with swb ---------------------------------------------------


def dump(*elements):
    return BoxDump("u", (800, 600), [Element(tag, rect) for tag, rect in elements])


def test_compare_box_within_and_outside_tolerance():
    swb_dump = dump(("html", None), ("p", (8.0, 8.0, 300.0, 19.5)))
    inside = compare_box("p", 1, (8.0, 8.0, 300.0, 18.5), swb_dump, 1.0)
    assert (inside.status, inside.outside, inside.delta) == ("ok", False, (0.0, 0.0, 0.0, 1.0))
    outside = compare_box("p", 1, (8.0, 8.0, 300.0, 18.0), swb_dump, 1.0)
    assert outside.outside
    assert outside.delta == (0.0, 0.0, 0.0, 1.5)
    assert not compare_box("p", 1, (8.0, 8.0, 300.0, 18.0), swb_dump, 2.0).outside


def test_compare_box_tag_missing_and_box_presence():
    swb_dump = dump(("html", None), ("div", (0.0, 0.0, 1.0, 1.0)))
    mismatch = compare_box("p", 1, (0.0, 0.0, 1.0, 1.0), swb_dump, 1.0)
    assert (mismatch.status, mismatch.tag, mismatch.outside) == ("tag-mismatch", "div", True)
    assert compare_box("p", 7, None, swb_dump, 1.0).status == "missing"
    assert compare_box("html", 0, None, swb_dump, 1.0).outside is False
    assert compare_box("html", 0, (0.0, 0.0, 1.0, 1.0), swb_dump, 1.0).status == "box-mismatch"
    assert compare_box("div", 1, None, swb_dump, 1.0).status == "box-mismatch"


def test_attach_swb_uses_the_document_index_and_skips_other_rows():
    swb_dump = dump(("html", None), ("p", (0.0, 0.0, 10.0, 10.0)), ("span", (0.0, 0.0, 5.0, 5.0)))
    result = CaseResult(
        "c",
        (800, 600),
        [
            box_row(tag="span", index=2, rect=(0.0, 0.0, 5.0, 5.0)),
            Row("js", "1", {"value": 1}),
            Row("boxes", "x", {"matched": False, "rect": None}),
        ],
    )
    attach_swb(result, swb_dump, 1.0)
    assert result.rows[0].swb.status == "ok"
    assert result.rows[1].swb is None
    assert result.rows[2].swb is None
    assert not any_outside([result])
    result.rows[0].swb = SwbBox("tag-mismatch", outside=True)
    assert any_outside([result])
    assert any_outside([CaseResult("c", (1, 1), swb_error="swb failed")])


def test_compare_ink_and_attach_it_from_a_screenshot():
    assert not compare_ink(100.0, (0, 0, 10, 10), 104.0, (0, 0, 10, 10), 1.0).outside
    assert compare_ink(100.0, (0, 0, 10, 10), 106.0, (0, 0, 10, 10), 1.0).outside
    assert not compare_ink(10.0, (0, 0, 2, 2), 12.0, (1, 0, 2, 2), 1.0).outside
    assert compare_ink(10.0, (0, 0, 2, 2), 10.0, (2, 0, 2, 2), 1.0).outside
    assert compare_ink(0.0, None, 1.0, (0, 0, 1, 1), 1.0).outside
    # A black 2x2 square at (11, 12) of a white screenshot; the row's area
    # is (10, 10, 5, 5).
    shot = Image.new("RGB", (20, 20), "white")
    for x in (11, 12):
        for y in (12, 13):
            shot.putpixel((x, y), (0, 0, 0))
    row = Row("ink", "#a[1]", {"ink": 4.0, "bbox": (1, 2, 2, 2), "area": (10.0, 10.0, 5.0, 5.0)})
    result = CaseResult("c", (20, 20), [row])
    attach_swb(result, dump(("html", None)), 1.0, shot)
    assert row.swb_ink is not None
    assert (row.swb_ink.ink, row.swb_ink.bbox, row.swb_ink.outside) == (4.0, (1, 2, 2, 2), False)
    assert format_row("c", row)[1] == "c  swb    #a[1]  ink=4 bbox=1,2,2,2  dink=0"
    assert not any_outside([result])


def test_pixels_queries_need_points():
    text = case_json(measure=[{"pixels": "#a", "points": [[0, 0], [5, -3]]}])
    (case,) = parse_cases(text)
    assert case.queries == (Query("pixels", "#a", points=((0, 0), (5, -3))),)
    for measure, message in [
        ([{"pixels": "#a"}], "pixels needs points"),
        ([{"pixels": "#a", "points": []}], "pixels needs points"),
        ([{"pixels": "#a", "points": [[1]]}], "pixels needs points"),
        ([{"pixels": "#a", "points": [[1, 2.5]]}], "pixels needs points"),
        ([{"pixels": "#a", "points": [[1, 2]], "props": ["x"]}], "props belongs to style"),
        ([{"boxes": "#a", "points": [[1, 2]]}], "points belongs to pixels"),
    ]:
        with pytest.raises(ProbeError, match=message):
            parse_cases(case_json(measure=measure), "f.json")


def test_pixels_queries_can_keep_the_caret():
    text = case_json(measure=[{"pixels": "#a", "points": [[0, 0]], "caret": True}])
    (case,) = parse_cases(text)
    assert case.queries == (Query("pixels", "#a", points=((0, 0),), caret=True),)
    for measure, message in [
        ([{"boxes": "#a", "caret": True}], "caret belongs to pixels"),
        ([{"pixels": "#a", "points": [[0, 0]], "caret": 1}], "caret"),
    ]:
        with pytest.raises(ProbeError, match=message):
            parse_cases(case_json(measure=measure), "f.json")


def test_pixels_in_a_screenshot_and_their_comparison():
    shot = Image.new("RGB", (20, 20), (255, 255, 255))
    shot.putpixel((11, 12), (10, 20, 30))
    area = (10.0, 10.0, 5.0, 5.0)
    # (1, 2) from the top left of the area is (11, 12); a point outside
    # the image is white.
    assert pixels_in(shot, area, [[1, 2], [0, 0], [50, 0], [-30, 0]]) == [
        (10, 20, 30),
        (255, 255, 255),
        (255, 255, 255),
        (255, 255, 255),
    ]
    row = Row(
        "pixels",
        "#a[1]",
        {"pixels": [(10, 20, 30), (255, 255, 255)], "points": [[1, 2], [0, 0]], "area": area},
    )
    result = CaseResult("c", (20, 20), [row])
    attach_swb(result, dump(("html", None)), 1.0, shot)
    assert row.swb_pixels is not None and not row.swb_pixels.outside
    assert not any_outside([result])
    assert format_row("c", row) == [
        "c  pixels  #a[1]  10,20,30 255,255,255",
        "c  swb    #a[1]  10,20,30 255,255,255",
    ]
    # Two levels are within the tolerance, three are not.
    assert not compare_pixels([(10, 20, 30)], [(12, 18, 30)]).outside
    assert compare_pixels([(10, 20, 30)], [(13, 20, 30)]).outside
    assert compare_pixels([(10, 20, 30)], []).outside
    row.swb_pixels = compare_pixels([(10, 20, 30)], [(40, 20, 30)])
    assert any_outside([result])
    assert "swb_pixels" in format_json([result])


@pytest.mark.usefixtures("chromium")
def test_probe_reads_pixels_in_chromium():
    html = (
        "<style>body{margin:0;background:#fff}#a{position:absolute;left:10px;top:20px;"
        "width:10px;height:10px;background:rgb(10,20,30)}</style><div id=a></div>"
    )
    case = Case("p", html, (100, 100), (Query("pixels", "#a", points=((0, 0), (9, 9), (10, 0))),))
    (result,) = asyncio.run(
        in_chromium(lambda page, directory: _probe_all([case], None, 1.0, page, directory))
    )
    assert result.rows[0].data["pixels"] == [(10, 20, 30), (10, 20, 30), (255, 255, 255)]
    assert result.rows[0].data["area"] == (10.0, 20.0, 10.0, 10.0)


def test_query_key_is_a_query_string():
    assert parse_cases(case_json())[0].query == ""
    assert parse_cases(case_json(query="?demo&t=5"))[0].query == "?demo&t=5"
    for bad in ("demo", "?a#b", 5):
        with pytest.raises(ProbeError, match="query"):
            parse_cases(case_json(query=bad))


@pytest.mark.usefixtures("chromium")
def test_the_query_key_reaches_the_page_in_chromium():
    case = Case(
        "q",
        "<p>x",
        (100, 100),
        (Query("js", "location.search"),),
        query="?demo&t=5",
    )
    (result,) = asyncio.run(
        in_chromium(lambda page, directory: _probe_all([case], None, 1.0, page, directory))
    )
    assert result.rows[0].data["value"] == "?demo&t=5"


def test_probe_command_with_a_screenshot():
    command = swb.probe_command(Path("swb"), "file:///p.html", (800, 600), Path("b.json"))
    assert "--screenshot" not in command
    command = swb.probe_command(
        Path("swb"), "file:///p.html", (800, 600), Path("b.json"), Path("s.png")
    )
    assert command[-4:] == ["--full-page", "--screenshot", "s.png", "file:///p.html"]


def test_probe_command_turns_animations_off_for_cases_without_them():
    command = swb.probe_command(Path("swb"), "file:///p.html", (800, 600), Path("b.json"))
    assert "--animations" not in command
    command = swb.probe_command(
        Path("swb"), "file:///p.html", (800, 600), Path("b.json"), animations=False
    )
    at = command.index("--animations")
    assert command[at + 1] == "off"


def test_serve_command_turns_animations_off_on_request():
    command = swb.serve_command(Path("swb"), (800, 600))
    assert "--animations" not in command
    command = swb.serve_command(Path("swb"), (800, 600), animations=False)
    at = command.index("--animations")
    assert command[at + 1] == "off"


def test_time_zone_in_the_case_file():
    text = (
        '{"time_zone": "UTC", "cases": ['
        '{"name": "a", "html": "<p>", "measure": [{"js": "1"}]},'
        '{"name": "b", "html": "<p>", "time_zone": "Asia/Kolkata", "measure": [{"js": "1"}]}]}'
    )
    a, b = parse_cases(text)
    assert (a.time_zone, b.time_zone) == ("UTC", "Asia/Kolkata")
    (c,) = parse_cases('{"cases": [{"name": "c", "html": "", "measure": [{"js": "1"}]}]}')
    assert c.time_zone is None


def test_time_zone_must_be_a_name():
    text = '{"cases": [{"name": "a", "html": "", "time_zone": 5, "measure": [{"js": "1"}]}]}'
    with pytest.raises(ProbeError, match="time_zone must be a non-empty string"):
        parse_cases(text)


def test_animations_flag_in_the_case_file():
    text = (
        '{"animations": true, "cases": ['
        '{"name": "a", "html": "<p>", "measure": [{"js": "1"}]},'
        '{"name": "b", "html": "<p>", "animations": false, "measure": [{"js": "1"}]}]}'
    )
    a, b = parse_cases(text)
    assert (a.animations, b.animations) == (True, False)
    (c,) = parse_cases('{"cases": [{"name": "c", "html": "", "measure": [{"js": "1"}]}]}')
    assert c.animations is False
    bad = '{"cases": [{"name": "d", "html": "", "animations": 1, "measure": [{"js": "1"}]}]}'
    with pytest.raises(ProbeError, match="animations must be true or false"):
        parse_cases(bad)


@pytest.mark.parametrize("name", ["css-animations", "css-transitions", "css-videojs-static"])
def test_animation_probe_files_parse(name):
    cases = read_cases(paths.repo_root() / "tools" / "probes" / f"{name}.json")
    assert len(cases) >= 6
    if name != "css-videojs-static":
        assert all(case.javascript and case.animations for case in cases)


def test_the_strategy_game_probe_files_parse():
    """M19 step 1b: the cases load the fixture's page with the web font links replaced and
    the init script inserted, and every file that they publish exists."""
    probes = paths.repo_root() / "tools" / "probes"
    game = read_cases(probes / "rts-game.json")
    assert len(game) >= 30
    assert game[0].name == "init-script-contract"
    for case in game:
        assert case.javascript
        assert all(source.is_file() for _, source in case.files), case.name
        assert dict(case.files)["rts-init.js"] == probes / "rts-init.js"
    page = game[1]
    assert 'src="rts-init.js"' in page.html
    assert "fonts.googleapis.com" not in page.html
    assert (
        "@font-face{font-family:'Alegreya Sans';font-weight:400;src:url(as400.woff2)" in page.html
    )
    assert "window.__fogbound" in page.html
    frames = read_cases(probes / "rts-frames.json")
    assert [case.name for case in frames] == ["title-until-chunks-ready", "play-30s"]
    assert "rts-init.js" not in frames[0].html


@pytest.mark.usefixtures("chromium")
def test_the_init_script_contract_of_the_strategy_game_in_chromium():
    """The init script alone (the first case of rts-game.json) gives the values that the answers
    file records: the virtual clock, the frame times, the timers and the fast mode."""
    probes = paths.repo_root() / "tools" / "probes"
    (case,) = [c for c in read_cases(probes / "rts-game.json") if c.name == "init-script-contract"]
    (result,) = asyncio.run(
        in_chromium(lambda page, directory: _probe_all([case], None, 1.0, page, directory))
    )
    answers = json.loads(
        (paths.repo_root() / "crates/engine/tests/data/rts-game.json").read_text(encoding="utf-8")
    )
    (recorded,) = [c for c in answers["cases"] if c["name"] == "init-script-contract"]
    assert [row.data["value"] for row in result.rows] == [r["value"] for r in recorded["results"]]
    assert result.rows[3].data["value"] == [["b", 1], ["a", 6], ["c", 228], ["d", 270, "x", "y"]]


@pytest.mark.usefixtures("chromium")
def test_animations_flag_keeps_animations_running_and_seekable():
    html = (
        "<style>body{margin:0;background:#fff}#a{width:20px;height:20px;background:#000;"
        "animation:f 10s linear both}@keyframes f{from{opacity:0}to{opacity:1}}</style>"
        "<div id=a></div><script>function seek(t){for(const a of document.getAnimations())"
        "{a.pause();a.currentTime=t}}</script>"
    )
    queries = (
        Query("js", "document.getAnimations().length"),
        Query("js", "(seek(5000), getComputedStyle(a).opacity)"),
        Query("pixels", "#a", points=((5, 5),)),
    )
    on = Case("on", html, (50, 50), queries, javascript=True, animations=True)
    off = Case("off", html, (50, 50), queries, javascript=True)
    result_on, result_off = asyncio.run(
        in_chromium(lambda page, directory: _probe_all([on, off], None, 1.0, page, directory))
    )
    assert [row.data.get("value") for row in result_on.rows[:2]] == [1, "0.5"]
    assert result_on.rows[2].data["pixels"] == [(127, 127, 127)]
    assert result_off.rows[0].data["value"] == 0


def test_any_error_finds_failed_queries():
    ok = CaseResult("c", (1, 1), [Row("js", "1", {"value": 1})])
    failed = CaseResult("d", (1, 1), [Row("boxes", "p[", {"error": "not a valid selector"})])
    assert not any_error([ok])
    assert any_error([ok, failed])


# --- Chromium and swb ------------------------------------------------------


@pytest.mark.usefixtures("chromium")
def test_example_in_chromium():
    cases = read_cases(EXAMPLE)
    results = asyncio.run(
        in_chromium(lambda page, directory: _probe_all(cases, None, 1.0, page, directory))
    )
    by_name = {result.name: result for result in results}
    floats = by_name["bfc-next-to-float"].rows
    assert [row.data["tag"] for row in floats] == ["div", "div", "p"]
    assert floats[0].data["rect"] == (8.0, 8.0, 100.0, 50.0)
    # The BFC root is narrowed by the float; its box is next to it.
    assert floats[1].data["rect"][0] == 108.0
    split = by_name["inline-split-over-two-lines"].rows
    assert [row.kind for row in split] == ["boxes", "rects", "rects"]
    assert split[1].data["rect"][1] < split[2].data["rect"][1]
    style = by_name["computed-line-height"].rows
    assert [row.data["style"]["line-height"] for row in style[:3]] == ["normal", "30px", "30px"]
    assert style[3].data == {"value": 600}


@pytest.mark.usefixtures("chromium")
def test_probe_runs_a_case_in_its_time_zone():
    queries = (
        Query("js", "new Date(2024, 6, 1).getTimezoneOffset()"),
        Query("js", "new Date(2024, 0, 1).getTimezoneOffset()"),
    )
    cases = [
        Case("utc", "<p>x", (400, 300), queries, (), "UTC"),
        Case("kolkata", "<p>x", (400, 300), queries, (), "Asia/Kolkata"),
        Case("zagreb", "<p>x", (400, 300), queries, (), "Europe/Zagreb"),
        Case("adelaide", "<p>x", (400, 300), queries, (), "Australia/Adelaide"),
    ]
    results = asyncio.run(
        in_chromium(lambda page, directory: _probe_all(cases, None, 1.0, page, directory))
    )
    values = {r.name: [row.data["value"] for row in r.rows] for r in results}
    assert values == {
        "utc": [0, 0],
        "kolkata": [-330, -330],
        "zagreb": [-120, -60],
        "adelaide": [-570, -630],
    }


@pytest.mark.usefixtures("chromium")
def test_probe_waits_for_web_fonts():
    # The font is used by a paragraph only, so layout starts its load; the
    # probe must wait for it before it runs the queries.
    html = (
        "<style>@font-face{font-family:W;src:url(x.ttf)}p{font-family:W}</style><body><p>text</p>"
    )
    font = paths.repo_root() / "fixtures/fonts/DejaVuSans.ttf"
    queries = (
        Query("js", "document.fonts.status"),
        Query("js", "[...document.fonts].every(f => f.status === 'loaded')"),
    )
    case = Case("w", html, (400, 300), queries, (("x.ttf", font),))
    (result,) = asyncio.run(
        in_chromium(lambda page, directory: _probe_all([case], None, 1.0, page, directory))
    )
    assert [row.data["value"] for row in result.rows] == ["loaded", True]


def test_parse_resources():
    (case,) = parse_cases(
        case_json(
            resources={
                "a.js": {"text": "x()", "delay_ms": 200},
                "b.css": {"text": "p{}", "content_type": "text/plain"},
            }
        )
    )
    assert case.resources == (
        Resource("a.js", "x()", 200, None),
        Resource("b.css", "p{}", 0, "text/plain"),
    )
    for bad in (
        {"../a.js": {"text": ""}},
        {"a.js": "x"},
        {"a.js": {"text": "", "delay_ms": -1}},
        {"a.js": {"text": "", "delay_ms": 20000}},
        {"a.js": {"text": "", "delay": 1}},
        {"a.js": {"text": "", "content_type": ""}},
    ):
        with pytest.raises(ProbeError):
            parse_cases(case_json(resources=bad))


def test_parse_resource_status_headers_and_options():
    (case,) = parse_cases(
        case_json(
            resources={
                "a.txt": {
                    "text": "x",
                    "status": 302,
                    "headers": {"Location": "b", "Set-Cookie": ["a=1", "b=2"]},
                    "options": {"status": 204, "headers": {"X-A": "1"}, "max_age": 600},
                },
                "b.txt": {"text": "y", "options": "permissive"},
            }
        )
    )
    first, second = case.resources
    assert first.status == 302
    assert first.headers == (("Location", "b"), ("Set-Cookie", "a=1"), ("Set-Cookie", "b=2"))
    assert first.options == {"status": 204, "headers": (("X-A", "1"),), "max_age": 600}
    assert (second.status, second.headers, second.options) == (200, (), "permissive")
    for bad in (
        {"a.txt": {"text": "", "status": 99}},
        {"a.txt": {"text": "", "headers": []}},
        {"a.txt": {"text": "", "headers": {"X": 1}}},
        {"a.txt": {"text": "", "options": "maybe"}},
        {"a.txt": {"text": "", "options": {"max_age": -1}}},
        {"a.txt": {"text": "", "options": {"nope": 1}}},
    ):
        with pytest.raises(ProbeError):
            parse_cases(case_json(resources=bad))


def test_parse_http_ranges_and_shot_step():
    (case,) = parse_cases(case_json())
    assert (case.http, case.ranges) == (False, True)
    (case,) = parse_cases(
        case_json(http=True, ranges=False, javascript=True, steps=[{"shot": "a-1.b"}])
    )
    assert (case.http, case.ranges, case.steps) == (True, False, ({"shot": "a-1.b"},))
    # M14 feature 6a: a server that claims `Accept-Ranges` and answers 200.
    (case,) = parse_cases(case_json(http=True, ranges="ignore"))
    assert (case.http, case.ranges) == (True, "ignore")
    # M14 feature 10a: hostile ways to serve the media files.
    (case,) = parse_cases(case_json(http=True, serve="endless-skip"))
    assert case.serve == "endless-skip"
    for bad in (
        {"http": True, "serve": "forever"},
        {"serve": "stall"},
        {"http": 1},
        {"ranges": "no"},
        {"javascript": True, "steps": [{"shot": ""}]},
        {"javascript": True, "steps": [{"shot": "a/b"}]},
        {"javascript": True, "steps": [{"shot": 1}]},
    ):
        with pytest.raises(ProbeError):
            parse_cases(case_json(**bad))


def test_range_header_parsing():
    from swbtools.probe_server import _range_of

    assert _range_of(None, 100) == "full"
    assert _range_of("bytes=0-", 100) == (0, 99)
    assert _range_of("bytes=10-19", 100) == (10, 19)
    assert _range_of("bytes=90-200", 100) == (90, 99)
    assert _range_of("bytes=-10", 100) == (90, 99)
    assert _range_of("bytes=-200", 100) == (0, 99)
    assert _range_of("bytes=100-", 100) is None
    assert _range_of("bytes=20-10", 100) == "full"
    assert _range_of("bytes=-0", 100) is None
    assert _range_of("bytes=0-1,5-6", 100) == "full"
    assert _range_of("items=0-1", 100) == "full"
    assert _range_of("bytes=a-b", 100) == "full"


def test_case_server_serves_files_with_ranges_and_logs_them(tmp_path):
    import http.client
    from urllib.parse import urlsplit

    from swbtools.probe_server import CaseServer, serve_case

    source = tmp_path / "source.bin"
    source.write_bytes(bytes(range(200)))
    case = Case("c", "<p>x", (400, 300), (), files=(("m.bin", source),), http=True)
    plain = Case("p", "<p>x", (400, 300), (), files=(("m.bin", source),), http=True, ranges=False)
    claims = Case(
        "i", "<p>x", (400, 300), (), files=(("m.bin", source),), http=True, ranges="ignore"
    )
    server = CaseServer(tmp_path)
    try:
        serve_case(case, 1, tmp_path, server)
        serve_case(plain, 2, tmp_path, server)
        serve_case(claims, 3, tmp_path, server)
        parts = urlsplit(server.origin)

        def get(folder, headers=None, method="GET"):
            connection = http.client.HTTPConnection(parts.hostname, parts.port)
            connection.request(method, f"/{folder}/m.bin", headers=headers or {})
            response = connection.getresponse()
            result = (response.status, dict(response.getheaders()), response.read())
            connection.close()
            return result

        status, headers, data = get("case-1")
        assert (status, len(data), headers["Accept-Ranges"]) == (200, 200, "bytes")
        status, headers, data = get("case-1", {"Range": "bytes=10-19"})
        assert (status, data, headers["Content-Range"]) == (
            206,
            bytes(range(10, 20)),
            "bytes 10-19/200",
        )
        status, headers, data = get("case-1", {"Range": "bytes=0-"})
        assert (status, len(data), headers["Content-Range"]) == (206, 200, "bytes 0-199/200")
        status, headers, data = get("case-1", {"Range": "bytes=500-"})
        assert (status, headers["Content-Range"], data) == (416, "bytes */200", b"")
        status, headers, data = get("case-1", method="HEAD")
        assert (status, headers["Content-Length"], data) == (200, "200", b"")
        status, headers, data = get("case-2", {"Range": "bytes=10-19"})
        assert (status, len(data), "Accept-Ranges" in headers) == (200, 200, False)
        # `ranges: "ignore"`: the whole body with `Accept-Ranges: bytes`.
        status, headers, data = get("case-3", {"Range": "bytes=10-19"})
        assert (status, len(data), headers["Accept-Ranges"]) == (200, 200, "bytes")
        assert "Content-Range" not in headers
        assert get("case-1/nope")[0] == 404
        connection = http.client.HTTPConnection(parts.hostname, parts.port)
        connection.request("GET", "/case-1/__log")
        log = json.loads(connection.getresponse().read())
        assert [(e["status"], e["sent"], e["headers"].get("range")) for e in log[:4]] == [
            (200, 200, None),
            (206, 10, "bytes=10-19"),
            (206, 200, "bytes=0-"),
            (416, 0, "bytes=500-"),
        ]
        assert log[1]["content_range"] == "bytes 10-19/200"
    finally:
        server.close()


def test_case_server_serves_media_files_in_hostile_ways(tmp_path, monkeypatch):
    import http.client
    import socket
    from urllib.parse import urlsplit

    from swbtools import probe_server
    from swbtools.probe_server import CaseServer, serve_case

    monkeypatch.setattr(probe_server, "HOSTILE_HOLD_S", 0.5)
    source = tmp_path / "source.mp4"
    source.write_bytes(bytes(range(200)))
    server = CaseServer(tmp_path)
    try:
        for number, serve in enumerate(("stall", "endless", "lie-range", "lie-total"), 1):
            case = Case(
                "c", "<p>x", (400, 300), (), files=(("m.mp4", source),), http=True, serve=serve
            )
            serve_case(case, number, tmp_path, server)
        parts = urlsplit(server.origin)

        def raw(folder, wait_s=2.0):
            data = b""
            with socket.create_connection((parts.hostname, parts.port)) as connection:
                connection.sendall(f"GET /{folder}/m.mp4 HTTP/1.1\r\nHost: x\r\n\r\n".encode())
                connection.settimeout(wait_s)
                try:
                    while chunk := connection.recv(1 << 16):
                        data += chunk
                except TimeoutError:
                    pass
            return data

        def ranged(folder, header):
            connection = http.client.HTTPConnection(parts.hostname, parts.port)
            connection.request("GET", f"/{folder}/m.mp4", headers={"Range": header})
            response = connection.getresponse()
            result = (response.status, response.getheader("Content-Range"), response.read())
            connection.close()
            return result

        # `stall`: no answer while the connection is held.
        assert raw("case-1", wait_s=0.3) == b""
        # `endless`: 200 without a length, the file, then the open connection.
        head, _, body = raw("case-2", wait_s=0.3).partition(b"\r\n\r\n")
        assert head.startswith(b"HTTP/1.0 200") and b"Content-Length" not in head
        assert body == bytes(range(200))
        # The lies start at the second answer.
        assert ranged("case-3", "bytes=0-")[:2] == (206, "bytes 0-199/200")
        assert ranged("case-3", "bytes=10-")[:2] == (206, "bytes 11-199/200")
        assert ranged("case-4", "bytes=0-")[:2] == (206, "bytes 0-199/200")
        assert ranged("case-4", "bytes=10-")[:2] == (206, "bytes 10-199/201")
    finally:
        server.close()


@pytest.mark.usefixtures("chromium")
def test_probe_media_case_over_http_with_a_shot_step(tmp_path):
    # A real media file played from the case server: the log shows the Range
    # request, and the shot step writes a PNG.
    media = paths.repo_root() / "fixtures" / "media" / "webm-vp8-video-only.webm"
    queries = (
        Query(
            "js",
            "new Promise(r => v.readyState >= 1 ? r() "
            ": v.addEventListener('loadedmetadata', r, {once: true}))",
        ),
        Query("js", "[v.duration, v.videoWidth, v.videoHeight]"),
        Query(
            "js", "fetch('__log').then(r => r.json()).then(l => [l[0].headers.range, l[0].status])"
        ),
    )
    html = "<video id=v src=a.webm preload=metadata></video>"
    case = Case(
        "m",
        html,
        (400, 300),
        queries,
        files=(("a.webm", media),),
        javascript=True,
        steps=({"wait": 100}, {"shot": "first"}),
        http=True,
    )
    results = asyncio.run(
        in_chromium(
            lambda page, directory: _probe_all([case], None, 1.0, page, directory, tmp_path)
        )
    )
    values = [row.data["value"] for row in results[0].rows]
    assert values[1:] == [[2, 320, 240], ["bytes=0-", 206]]
    assert (tmp_path / "m-first.png").read_bytes().startswith(b"\x89PNG")


def test_case_server_answers_every_method_and_logs_the_requests(tmp_path):
    import http.client
    import json
    from urllib.parse import urlsplit

    from swbtools.probe_server import CaseServer, serve_case

    resources = (
        Resource(
            "r.txt",
            "text $OTHER",
            0,
            None,
            201,
            (("X-A", "1"), ("Access-Control-Allow-Origin", "$ORIGIN")),
            "permissive",
        ),
        Resource("d.txt", "", 0, None, 200, (), "deny"),
    )
    case = Case("c", "<p>$ORIGIN $FOLDER", (400, 300), (), resources=resources)
    server = CaseServer(tmp_path)
    try:
        _page, url = serve_case(case, 7, tmp_path, server)
        parts = urlsplit(url)
        assert server.other_origin != server.origin
        assert (tmp_path / "case-7" / "case-7.html").read_text() == f"<p>{server.origin} case-7"

        def call(method, path, headers=None, body=None, origin=server.origin):
            host, port = urlsplit(origin).hostname, urlsplit(origin).port
            connection = http.client.HTTPConnection(host, port)
            connection.request(method, f"/case-7/{path}", body, headers or {})
            response = connection.getresponse()
            data = response.read()
            result = (response.status, dict(response.getheaders()), data)
            connection.close()
            return result

        call("GET", "case-7.html")
        status, headers, data = call("PUT", "r.txt", {"X-B": "2", "Cookie": "k=v"}, b"body")
        assert (status, headers["X-A"], data.decode()) == (201, "1", f"text {server.other_origin}")
        assert headers["Access-Control-Allow-Origin"] == server.origin
        assert headers["Content-Type"] == "text/plain"
        status, headers, _ = call(
            "OPTIONS",
            "r.txt",
            {
                "Origin": "http://page.test",
                "Access-Control-Request-Method": "PUT",
                "Access-Control-Request-Headers": "x-b",
            },
            origin=server.other_origin,
        )
        assert status == 204
        assert headers["Access-Control-Allow-Origin"] == "http://page.test"
        assert headers["Access-Control-Allow-Methods"] == "PUT"
        assert headers["Access-Control-Allow-Headers"] == "x-b"
        assert headers["Access-Control-Allow-Credentials"] == "true"
        assert call("OPTIONS", "d.txt")[:1] == (200,)
        assert call("OPTIONS", "missing.txt")[0] == 404
        _status, _headers, data = call("GET", "__log")
        log = json.loads(data)
        assert [(e["method"], e["path"], e["server"]) for e in log] == [
            ("PUT", "r.txt", "main"),
            ("OPTIONS", "r.txt", "other"),
            ("OPTIONS", "d.txt", "main"),
            ("OPTIONS", "missing.txt", "main"),
        ]
        assert log[0]["cookie"] == "k=v" and log[0]["body"] == "body"
        assert log[0]["headers"] == {"x-b": "2"}
        # Loading the page again starts a new log.
        call("GET", "case-7.html")
        assert json.loads(call("GET", "__log")[2]) == []
        assert parts.path == "/case-7/case-7.html"
    finally:
        server.close()


@pytest.mark.usefixtures("chromium")
def test_probe_serves_resources_after_their_delay():
    # The parser waits for the delayed script; a timer runs meanwhile.
    html = (
        "<script>var L = []; setTimeout(() => L.push('t'), 0)</script>"
        "<script src=b.js></script><script>L.push('after')</script>"
    )
    resources = (
        Resource("b.js", "L.push('b')", 300, None),
        Resource("c.txt", "text", 0, "text/x-test"),
    )
    queries = (
        Query("js", "L.join()"),
        Query("js", "location.protocol"),
        Query("js", "fetch('c.txt').then(r => r.headers.get('content-type'))"),
    )
    case = Case("r", html, (400, 300), queries, javascript=True, resources=resources)
    (result,) = asyncio.run(
        in_chromium(lambda page, directory: _probe_all([case], None, 1.0, page, directory))
    )
    assert [row.data["value"] for row in result.rows] == ["t,b,after", "http:", "text/x-test"]


@pytest.mark.usefixtures("chromium")
def test_errors_do_not_stop_the_run():
    case = Case("e", "<p>x", (400, 300), (Query("boxes", "p["), Query("js", "("), Query("js", "1")))
    (result,) = asyncio.run(
        in_chromium(lambda page, directory: _probe_all([case], None, 1.0, page, directory))
    )
    assert [("error" in row.data) for row in result.rows] == [True, True, False]


@pytest.mark.usefixtures("chromium")
def test_probe_with_swb_on_the_example(capsys):
    binary = swb.find_swb()
    if binary is None:
        pytest.skip("the swb binary does not exist")
    status = probe([EXAMPLE], ["bfc-next-to-float"], binary, 1.0, False)
    out = capsys.readouterr().out
    assert status == 0, out
    assert out.count("  swb    (#f, #b, #b > p)[") == 3
    assert "!" not in out


@pytest.mark.usefixtures("chromium")
def test_probe_json_output(capsys):
    assert probe([EXAMPLE], ["computed-line-height"], None, 1.0, True) == 0
    data = json.loads(capsys.readouterr().out)
    assert data["cases"][0]["name"] == "computed-line-height"


# --- Steps -----------------------------------------------------------------


def parse_steps(steps, javascript=True):
    text = json.dumps(
        {
            "javascript": javascript,
            "cases": [{"name": "a", "html": "<p>x", "steps": steps, "measure": [{"js": "1"}]}],
        }
    )
    return parse_cases(text, "steps.json")[0].steps


def test_steps_all_kinds_parse():
    steps = [
        {"click": "#a"},
        {"click": [10, 20.5], "modifiers": ["Shift", "Control"]},
        {"dblclick": "#a"},
        {"tripleclick": [3, 4]},
        {"ime": "set:ni"},
        {"ime": "commit:"},
        {"ime": "cancel"},
        {"rightclick": [1, 2]},
        {"middleclick": "#a"},
        {"hover": "#a"},
        {"mousedown": "left"},
        {"mouseup": "right"},
        {"type": "abc"},
        {"key": "Shift+Tab"},
        {"keydown": "ArrowUp"},
        {"keyup": "ArrowUp"},
        {"wheel": [0, 100]},
        {"lockmove": [3, -4.5]},
        {"keydown": "ShiftRight"},
        {"wait": 0},
        {"focus": "#a"},
        {"eval": "1"},
        {"record": "1"},
        {"viewport": [400, 300]},
        {"colorScheme": "dark"},
        {"reducedMotion": "reduce"},
        {"back": True},
        {"forward": True},
    ]
    assert parse_steps(steps) == tuple(steps)


@pytest.mark.parametrize(
    "steps, message",
    [
        ("click", "steps must be a list"),
        ([{}], "an object with one key"),
        (["click"], "an object with one key"),
        ([{"click": "#a", "hover": "#b"}], "an object with one key"),
        ([{"jump": "#a"}], "unknown step 'jump'"),
        ([{"click": ""}], "bad argument for click"),
        ([{"ime": "fly"}], "bad argument for ime"),
        ([{"ime": "set"}], "bad argument for ime"),
        ([{"tripleclick": ""}], "bad argument for tripleclick"),
        ([{"click": [1]}], "bad argument for click"),
        ([{"click": [True, 2]}], "bad argument for click"),
        ([{"wheel": "#a"}], "bad argument for wheel"),
        ([{"lockmove": "#a"}], "bad argument for lockmove"),
        ([{"lockmove": [1]}], "bad argument for lockmove"),
        ([{"wait": -1}], "bad argument for wait"),
        ([{"wait": True}], "bad argument for wait"),
        ([{"wait": 1.5}], "bad argument for wait"),
        ([{"mousedown": "up"}], "bad argument for mousedown"),
        ([{"type": ""}], "bad argument for type"),
        ([{"key": 5}], "bad argument for key"),
        ([{"keydown": ""}], "bad argument for keydown"),
        ([{"keyup": 5}], "bad argument for keyup"),
        ([{"viewport": [0, 300]}], "bad argument for viewport"),
        ([{"viewport": "800x600"}], "bad argument for viewport"),
        ([{"colorScheme": "blue"}], "bad argument for colorScheme"),
        ([{"reducedMotion": "yes"}], "bad argument for reducedMotion"),
        ([{"back": 1}], "bad argument for back"),
        ([{"forward": "yes"}], "bad argument for forward"),
        ([{"type": "a", "modifiers": ["Shift"]}], "bad modifiers"),
        ([{"click": "#a", "modifiers": ["Super"]}], "bad modifiers"),
        ([{"click": "#a", "modifiers": "Shift"}], "bad modifiers"),
    ],
)
def test_bad_steps(steps, message):
    with pytest.raises(ProbeError, match=message):
        parse_steps(steps)


def test_steps_name_the_step_number():
    with pytest.raises(ProbeError, match="step 2"):
        parse_steps([{"click": "#a"}, {"wait": "x"}])


def test_steps_need_javascript():
    with pytest.raises(ProbeError, match="steps need javascript"):
        parse_steps([{"click": "#a"}], javascript=False)


# --- Frames ----------------------------------------------------------------


def test_js_queries_and_point_steps_take_a_frame():
    text = json.dumps(
        {
            "javascript": True,
            "cases": [
                {
                    "name": "a",
                    "html": "<iframe id=f srcdoc='<p>x'></iframe>",
                    "steps": [{"click": "p", "frame": "#f"}, {"hover": [1, 2]}],
                    "measure": [{"js": "1"}, {"js": "document.title", "frame": "#f >> #g"}],
                }
            ],
        }
    )
    case = parse_cases(text, "frames.json")[0]
    assert [q.frame for q in case.queries] == [None, "#f >> #g"]
    assert case.steps[0] == {"click": "p", "frame": "#f"}


@pytest.mark.parametrize(
    "case, message",
    [
        ({"steps": [{"click": [1, 2], "frame": "#f"}]}, "frame .* belongs to a point step"),
        ({"steps": [{"type": "a", "frame": "#f"}]}, "frame .* belongs to a point step"),
        ({"steps": [{"click": "p", "frame": ""}]}, "frame .* belongs to a point step"),
        ({"steps": [{"click": "p", "frame": 3}]}, "frame .* belongs to a point step"),
        ({"measure": [{"boxes": "p", "frame": "#f"}]}, "frame belongs to js"),
        ({"measure": [{"js": "1", "frame": ""}]}, "frame must be a non-empty string"),
    ],
)
def test_bad_frame_options(case, message):
    item = {"name": "a", "html": "<p>x", "measure": [{"js": "1"}]}
    item.update(case)
    text = json.dumps({"javascript": True, "cases": [item]})
    with pytest.raises(ProbeError, match=message):
        parse_cases(text, "frames.json")


def test_swb_gets_the_frame_of_each_js_query():
    queries = (
        Query("js", "a"),
        Query("boxes", "p"),
        Query("js", "b", frame="#f"),
        Query("js", "c", frame="#f"),
        Query("js", "d", frame="#f >> #g"),
        Query("js", "e"),
    )
    assert eval_arguments(queries) == [
        "--eval=a",
        "--eval-frame=#f",
        "--eval=b",
        "--eval=c",
        "--eval-frame=#f >> #g",
        "--eval=d",
        "--eval-frame=",
        "--eval=e",
    ]


FRAME_PAGE = (
    "<!DOCTYPE html><body style='margin:0'>"
    "<iframe id=f style='position:absolute;left:100px;top:50px;width:200px;height:100px;border:0'"
    " srcdoc=\"<body style='margin:0'><button id=b onclick='this.id=&quot;done&quot;'"
    " style='width:50px;height:30px'>x</button>"
    "<iframe id=g style='position:absolute;top:60px;width:100px;height:30px;border:0'"
    " srcdoc='<p id=deep>d</p>'></iframe>\"></iframe>"
)


@pytest.mark.usefixtures("chromium")
def test_probe_evaluates_in_a_frame_and_clicks_in_it():
    cases = parse_cases(
        json.dumps(
            {
                "javascript": True,
                "cases": [
                    {
                        "name": "frames",
                        "html": FRAME_PAGE,
                        "steps": [{"click": "#b", "frame": "#f"}],
                        "measure": [
                            {
                                "js": "document.getElementById('done') ? 'clicked' : 'not'",
                                "frame": "#f",
                            },
                            {
                                "js": "document.getElementById('deep').textContent",
                                "frame": "#f >> #g",
                            },
                            {"js": "document.getElementById('f') ? 'top' : 'frame'"},
                        ],
                    }
                ],
            }
        ),
        "frames.json",
    )
    results = asyncio.run(
        in_chromium(lambda page, directory: _probe_all(cases, None, 1.0, page, directory))
    )
    values = [row.data["value"] for row in results[0].rows]
    assert values == ["clicked", "d", "top"]


@pytest.mark.usefixtures("chromium")
def test_swb_answers_a_frame_query(capsys, tmp_path):
    binary = swb.find_swb()
    if binary is None:
        pytest.skip("the swb binary does not exist")
    path = tmp_path / "frames.json"
    path.write_text(
        json.dumps(
            {
                "javascript": True,
                "cases": [
                    {
                        "name": "q",
                        "html": FRAME_PAGE,
                        "measure": [
                            {"js": "1"},
                            {"js": "1", "frame": "#f"},
                            {"js": "1", "frame": "#nope"},
                            {"js": "2"},
                        ],
                    }
                ],
            }
        )
    )
    status = probe([path], ["q"], binary, 1.0, False)
    out = capsys.readouterr().out
    # The top-level document and the frame answer; a path that finds no frame
    # is an error.
    assert status == 1, out
    assert 'FrameError: no iframe matches "#nope"' in out
    assert out.count("  swb    1  1\n") == 2
    assert out.count("  swb    2  2\n") == 1


@pytest.mark.usefixtures("chromium")
def test_probe_reports_a_frame_path_that_finds_no_frame():
    cases = parse_cases(
        json.dumps(
            {
                "javascript": True,
                "cases": [
                    {
                        "name": "missing",
                        "html": FRAME_PAGE,
                        "measure": [
                            {"js": "1", "frame": "#nope"},
                            {"js": "1", "frame": "#f >> #b"},
                        ],
                    }
                ],
            }
        ),
        "frames.json",
    )
    results = asyncio.run(
        in_chromium(lambda page, directory: _probe_all(cases, None, 1.0, page, directory))
    )
    errors = [row.data["error"] for row in results[0].rows]
    assert "nothing matches '#nope'" in errors[0]
    assert "is not an iframe" in errors[1]


@pytest.mark.usefixtures("chromium")
def test_probe_runs_a_case_after_one_that_ends_in_fullscreen():
    """Chromium keeps the window fullscreen after the navigation and refuses
    `set_viewport_size`; the probe puts the window back first (M15 step 1b)."""
    text = json.dumps(
        {
            "javascript": True,
            "cases": [
                {
                    "name": "enter",
                    "html": "<div id=a>x</div>",
                    "measure": [
                        {"js": "document.getElementById('a').requestFullscreen().then(() => 1)"},
                        {"js": "document.fullscreenElement && document.fullscreenElement.id"},
                    ],
                },
                {
                    "name": "next",
                    "html": "<p id=p>y</p>",
                    "viewport": [320, 200],
                    "measure": [{"js": "[innerWidth, innerHeight, !!document.fullscreenElement]"}],
                },
            ],
        }
    )
    cases = parse_cases(text, "fullscreen.json")
    results = asyncio.run(
        in_chromium(lambda page, directory: _probe_all(cases, None, 1.0, page, directory))
    )
    entered = [row.data.get("value") for row in results[0].rows]
    assert entered == [1, "a"]
    assert results[1].rows[0].data["value"] == [320, 200, False]


def test_case_server_logs_referer_and_fetch_metadata_headers(tmp_path):
    import http.client
    from urllib.parse import urlsplit

    from swbtools.probe_server import CaseServer, serve_case

    case = Case("c", "<p>x", (400, 300), (), resources=(Resource("r.txt", "text"),))
    server = CaseServer(tmp_path)
    try:
        serve_case(case, 1, tmp_path, server)
        parts = urlsplit(server.origin)
        connection = http.client.HTTPConnection(parts.hostname, parts.port)
        sent = {
            "Referer": "http://page.test/p",
            "Sec-Fetch-Dest": "image",
            "Sec-Fetch-Mode": "no-cors",
            "Sec-Fetch-Site": "same-origin",
            "Sec-Fetch-User": "?1",
            "Upgrade-Insecure-Requests": "1",
            "X-Unlisted-Name": "dropped?",
            "Accept-Encoding": "identity",
        }
        connection.request("GET", "/case-1/r.txt", headers=sent)
        connection.getresponse().read()
        connection.request("GET", "/case-1/__log")
        (entry,) = json.loads(connection.getresponse().read())
        connection.close()
    finally:
        server.close()
    # The names are logged in lowercase; `x-*` headers stay; others are dropped.
    assert entry["headers"] == {
        "referer": "http://page.test/p",
        "sec-fetch-dest": "image",
        "sec-fetch-mode": "no-cors",
        "sec-fetch-site": "same-origin",
        "sec-fetch-user": "?1",
        "upgrade-insecure-requests": "1",
        "x-unlisted-name": "dropped?",
    }
