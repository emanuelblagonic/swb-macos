"""`swbtools.gui_checks`: what the two GUI tools share (no browser, no X server)."""

import json

from swbtools import gui_checks


def test_a_result_passes_only_when_every_check_passes():
    result = gui_checks.Result()
    assert result.passed
    result.expect("a", True)
    assert result.passed
    result.expect("b", False, "detail")
    assert not result.passed
    assert [c.name for c in result.checks] == ["a", "b"]


def test_count_log_counts_the_lines_with_the_text():
    result = gui_checks.Result(log_lines=["pointer lock: the cursor is grabbed", "x", "is grabbed"])
    assert gui_checks.count_log(result, "is grabbed") == 2
    assert gui_checks.count_log(result, "the cursor is grabbed") == 1
    assert gui_checks.count_log(result, "released") == 0


def test_the_json_report_has_the_checks_and_the_notes(capsys):
    result = gui_checks.Result(notes={"renderer": "llvmpipe"})
    result.expect("a", True, "d")
    gui_checks.report(result, as_json=True)
    report = json.loads(capsys.readouterr().out)
    assert report["passed"] is True
    assert report["notes"] == {"renderer": "llvmpipe"}
    assert report["checks"] == [{"name": "a", "passed": True, "detail": "d"}]


def test_the_text_report_has_one_line_a_check(capsys):
    result = gui_checks.Result()
    result.expect("a", True)
    result.expect("b", False, "why")
    gui_checks.report(result, as_json=False)
    lines = capsys.readouterr().out.splitlines()
    assert lines[0].startswith("ok   a")
    assert lines[1].startswith("FAIL b") and lines[1].endswith("why")
