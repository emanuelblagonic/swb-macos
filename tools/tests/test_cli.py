"""The arguments of `swbtools` commands that more than one command takes."""

import argparse
import os

import pytest

from swbtools import cli, paths, probe_cases


def test_a_query_starts_with_a_question_mark_and_has_no_fragment():
    assert cli.query_argument("") == ""
    assert cli.query_argument("?demo") == "?demo"
    for bad in ("demo", "#x", "/../", "?a#b"):
        with pytest.raises(argparse.ArgumentTypeError):
            cli.query_argument(bad)
    parser = cli.build_parser()
    args = parser.parse_args(["animation-cpu", "x", "--query", "?demo"])
    assert args.query == "?demo"
    with pytest.raises(SystemExit):
        parser.parse_args(["gui-latency", "x", "--query", "#x"])


def test_the_probe_files_and_the_command_line_share_the_query_rule():
    assert probe_cases.query_problem("") is None
    assert probe_cases.query_problem("?a=1") is None
    assert probe_cases.query_problem("a") is not None
    assert probe_cases.query_problem("?a#b") is not None


def test_temporary_files_go_to_the_repository(monkeypatch):
    monkeypatch.setenv("TMPDIR", "/set/by/hand")
    paths.use_repo_tmp()
    assert os.environ["TMPDIR"] == "/set/by/hand"
    monkeypatch.delenv("TMPDIR")
    paths.use_repo_tmp()
    assert os.environ["TMPDIR"] == str(paths.repo_root() / "tmp")
