"""`swbtools gui-pointer-lock`: the real GUI on a private Xvfb."""

import shutil

import pytest

from swbtools import gui_pointer_lock, paths

RELEASE = paths.repo_root() / "target" / "release" / "swb"


@pytest.mark.skipif(shutil.which("Xvfb") is None, reason="Xvfb is not installed")
@pytest.mark.skipif(not RELEASE.is_file(), reason="the release binary is not built")
def test_the_scenario_passes_in_the_real_gui(capsys):
    assert gui_pointer_lock.run(RELEASE, as_json=False) == 0, capsys.readouterr().out
