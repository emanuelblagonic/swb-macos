"""`just check-all` (tools/swbtools/check_all.py) with small scripts in place of the checks."""

import re
import subprocess
import threading

import pytest

from swbtools import check_all, paths, test_run
from swbtools.check_all import Result


def names(stages: list[check_all.Stage]) -> list[str]:
    return [name for stage in stages for lane in stage for name in lane]


def dependencies(recipe: str) -> set[str]:
    """The checks that a recipe of the justfile runs before its own lines."""
    text = (paths.repo_root() / "justfile").read_text(encoding="utf-8")
    line = re.search(rf"^{recipe}:(.*)$", text, re.MULTILINE)
    assert line, recipe
    return set(line[1].split())


def test_it_runs_the_checks_of_the_recipes():
    assert set(names(check_all.stages(False, True, False))) == dependencies("check")
    # `main` runs `ffmpeg` before the stages.
    media = dependencies("check") | dependencies("check-media") - {"ffmpeg"}
    assert set(names(check_all.stages(True, True, False))) == media
    no_asan = dependencies("check") | dependencies("check-media-no-asan") - {"ffmpeg"}
    assert set(names(check_all.stages(True, False, False))) == no_asan
    webgl = dependencies("check") | dependencies("check-webgl")
    assert set(names(check_all.stages(False, True, True))) == webgl


def test_the_tests_run_one_after_another_after_all_other_checks():
    for stage in check_all.stages(True, True, True)[:-1]:
        assert not {"test", "test-media", "test-webgl"} & {name for lane in stage for name in lane}
    assert check_all.stages(True, True, True)[-1] == [
        ["test", "test-media", "test-webgl", "hostile-webgl"]
    ]


@pytest.fixture
def tree(tmp_path, monkeypatch):
    """A repository with a justfile whose recipes the test writes."""
    root = tmp_path / "root"
    root.mkdir()
    monkeypatch.setattr(check_all, "ROOT", root)
    monkeypatch.setattr(check_all, "RUNS", root / "tmp" / "check")
    monkeypatch.setattr(test_run, "ROOT", root)
    (root / ".gitignore").write_text("/tmp\n")
    subprocess.run(["git", "init", "--quiet", str(root)], check=True)
    subprocess.run(["git", "-C", str(root), "add", "--all"], check=True)

    def write(**recipes: str) -> None:
        lines = {name.replace("_", "-"): "true" for name in dependencies("check")}
        lines |= {name.replace("_", "-"): text for name, text in recipes.items()}
        text = "".join(f"{name}:\n    @{line}\n" for name, line in lines.items())
        (root / "justfile").write_text(text)

    write()
    return write


def test_all_checks_pass(tree, capsys):
    assert check_all.main([]) == 0
    text = capsys.readouterr().out
    assert re.search(r"^PASSED: 5 checks in 0 min \d+ s, git tree [0-9a-f]{12}$", text, re.M)


def test_a_failed_check_does_not_stop_the_others(tree, capsys):
    tree(fmt_check="echo 'error: bad format'; exit 1", test="echo 'the tests ran'; exit 1")
    assert check_all.main([]) == test_run.EXIT_FAILED
    text = capsys.readouterr().out
    assert "FAILED: fmt-check, exit 1" in text and "error: bad format" in text
    assert "FAILED: test, exit 1" in text and "the tests ran" in text
    assert re.search(r"tools-check +ok", text) and "FAILED: 5 checks" in text


def test_undecided_tests_are_neither_passed_nor_failed(tree, capsys):
    tree(test="exit 3")
    assert check_all.main([]) == test_run.EXIT_UNDECIDED
    text = capsys.readouterr().out
    assert "\nUNDECIDED: 5 checks" in text and "just retry-undecided" in text
    # The same code of a check that is not the test runner is a failure.
    tree(tools_check="exit 3", test="exit 3")
    assert check_all.main([]) == test_run.EXIT_FAILED
    assert "just retry-undecided" not in capsys.readouterr().out


def test_without_ffmpeg_the_media_checks_do_not_run(tree, capsys):
    tree(ffmpeg="exit 1")
    assert check_all.main(["--media"]) == test_run.EXIT_FAILED
    text = capsys.readouterr().out
    assert "no FFmpeg" in text and "FAILED: 6 checks" in text


def test_the_notices_are_not_docs(tree, capsys):
    tree(test="echo new >THIRD_PARTY_NOTICES.md")
    assert check_all.main([]) == test_run.EXIT_FAILED
    assert "during the run: THIRD_PARTY_NOTICES.md" in capsys.readouterr().out


def test_a_file_that_changes_during_the_run_makes_it_red(tree, capsys):
    tree(test="echo 'fn f() {}' >lib.rs")
    assert check_all.main([]) == test_run.EXIT_FAILED
    assert "files changed during the run: lib.rs" in capsys.readouterr().out
    tree(test="mkdir -p docs tools; echo new >docs/devlog.md; echo new >tools/load_sensitive.toml")
    assert check_all.main([]) == 0


def test_lanes_run_at_the_same_time(tmp_path):
    together = threading.Barrier(2, timeout=10)

    def run(name: str) -> Result:
        if name in ("a", "c"):
            together.wait()
        return Result(name, 0, 0.0, tmp_path / name)

    results = check_all.run_stage([["a", "b"], ["c"]], run)
    assert [result.name for result in results] == ["a", "b", "c"]


def test_a_check_that_did_not_run_is_an_error(tmp_path, monkeypatch):
    monkeypatch.setattr(threading, "excepthook", lambda _: None)

    def run(name: str) -> Result:
        raise OSError(name)

    with pytest.raises(RuntimeError, match="2 checks did not run"):
        check_all.run_stage([["a", "b"]], run)


@pytest.mark.parametrize("code", [-2, 130])
def test_after_a_signal_no_further_check_starts(code, tmp_path):
    seen = []

    def run(name: str) -> Result:
        seen.append(name)
        return Result(name, code, 0.0, tmp_path / name)

    with pytest.raises(RuntimeError, match="1 checks did not run"):
        check_all.run_stage([["a", "b"]], run)
    assert seen == ["a"]


def test_the_sanitizers_belong_to_media():
    with pytest.raises(SystemExit):
        check_all.main(["--no-asan"])
