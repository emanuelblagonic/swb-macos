"""`swbtools gui-voxel`: the pure parts, and the real GUI on a private Xvfb
(only with the environment variable `SWB_WEBGL_BINARY`)."""

import os
import shutil
from pathlib import Path

import pytest

from swbtools import gui_voxel


def test_llvmpipe_sets_the_environment_of_just_test_webgl():
    env = gui_voxel.renderer_environment("llvmpipe", Path("/x/50_mesa.json"))
    assert env == {
        "__EGL_VENDOR_LIBRARY_FILENAMES": "/x/50_mesa.json",
        "LIBGL_ALWAYS_SOFTWARE": "1",
        "LP_NUM_THREADS": "2",
    }


def test_the_default_renderer_leaves_the_environment_alone():
    assert gui_voxel.renderer_environment("default", None) == {}
    assert gui_voxel.renderer_environment("default", Path("/x")) == {}


def test_llvmpipe_needs_a_vendor_file_and_other_renderers_are_refused():
    with pytest.raises(FileNotFoundError):
        gui_voxel.renderer_environment("llvmpipe", None)
    with pytest.raises(ValueError, match="unknown renderer"):
        gui_voxel.renderer_environment("gpu", None)


def test_the_vendor_file_is_the_one_that_names_mesa(tmp_path, monkeypatch):
    monkeypatch.delenv("SWB_TEST_EGL_VENDOR_FILE", raising=False)
    (tmp_path / "10_nvidia.json").write_text('{"library_path": "libEGL_nvidia.so.0"}')
    (tmp_path / "50_mesa.json").write_text('{"library_path": "libEGL_mesa.so.0"}')
    assert gui_voxel.vendor_file(tmp_path) == tmp_path / "50_mesa.json"
    assert gui_voxel.vendor_file(tmp_path / "missing") is None
    monkeypatch.setenv("SWB_TEST_EGL_VENDOR_FILE", "/elsewhere.json")
    assert gui_voxel.vendor_file(tmp_path) == Path("/elsewhere.json")


def _window(pixels: list[tuple[int, int, int]]) -> bytes:
    """A window picture (blue, green, red, unused) of RGB pixels."""
    return b"".join(bytes([b, g, r, 0]) for r, g, b in pixels)


def _frame(pixels: list[tuple[int, int, int]]) -> bytes:
    return b"".join(bytes(p) for p in pixels)


def test_the_frame_difference_counts_values_over_16():
    same = [(10, 20, 30), (200, 100, 50)]
    assert gui_voxel.frame_difference(_window(same), _frame(same)) == (0.0, 0.0)
    other = [(10, 20, 30), (200, 100, 70)]  # one value differs by 20
    mean, over = gui_voxel.frame_difference(_window(same), _frame(other))
    assert mean == pytest.approx(20 / 6)
    assert over == pytest.approx(1 / 6)


def test_a_window_with_red_and_blue_swapped_is_a_difference():
    mean, _ = gui_voxel.frame_difference(_window([(255, 0, 0)]), _frame([(0, 0, 255)]))
    assert mean == pytest.approx(510 / 3)


def test_pictures_of_other_sizes_are_an_error():
    with pytest.raises(ValueError, match="different sizes"):
        gui_voxel.frame_difference(_window([(0, 0, 0)] * 2), _frame([(0, 0, 0)]))


def test_the_spread_of_a_flat_picture_is_zero():
    assert gui_voxel.spread(_window([(40, 40, 40)] * 4)) == 0.0
    assert gui_voxel.spread(_window([(0, 0, 0), (255, 255, 255)])) > 100


BINARY = os.environ.get("SWB_WEBGL_BINARY")


@pytest.mark.skipif(shutil.which("Xvfb") is None, reason="Xvfb is not installed")
@pytest.mark.skipif(not BINARY, reason="SWB_WEBGL_BINARY does not name a webgl build")
def test_the_scenario_passes_in_the_real_gui(capsys):
    assert gui_voxel.run(Path(BINARY or ""), "llvmpipe", as_json=False) == 0, (
        capsys.readouterr().out
    )
