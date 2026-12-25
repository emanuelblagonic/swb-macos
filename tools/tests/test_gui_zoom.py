"""`swbtools gui-zoom`: the real GUI on a private Xvfb."""

import shutil

import pytest

from swbtools import gui_zoom, paths

RELEASE = paths.repo_root() / "target" / "release" / "swb"


@pytest.mark.skipif(shutil.which("Xvfb") is None, reason="Xvfb is not installed")
@pytest.mark.skipif(not RELEASE.is_file(), reason="the release binary is not built")
def test_the_scenario_passes_in_the_real_gui(capsys):
    assert gui_zoom.run(RELEASE, as_json=False) == 0, capsys.readouterr().out
