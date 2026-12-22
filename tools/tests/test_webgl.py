"""The WebGL renderer option (`--webgl`, M23 step 1b): flags, environment, parsing."""

import json

import pytest

from swbtools import browser, cli, webgl


@pytest.fixture(autouse=True)
def _clean_environment(monkeypatch):
    monkeypatch.delenv(webgl.WEBGL_ENV, raising=False)
    monkeypatch.delenv(webgl.EGL_VENDOR_FILE_ENV, raising=False)
    monkeypatch.delenv(webgl.TEST_EGL_VENDOR_FILE_ENV, raising=False)


def test_the_default_renderer_adds_no_flags():
    assert webgl.flags(None) == []
    assert webgl.flags("swiftshader") == []
    assert browser.chromium_args() == browser.CHROMIUM_ARGS


def test_each_renderer_has_its_flags(monkeypatch):
    assert "--use-angle=vulkan" in webgl.flags("gpu-vulkan")
    assert "--use-angle=gl-egl" in webgl.flags("gpu-egl")
    assert webgl.flags("llvmpipe") == webgl.flags("gpu-egl")
    monkeypatch.setenv(webgl.WEBGL_ENV, "gpu-vulkan")
    assert browser.chromium_args(["--js-flags=--jitless"])[-1] == "--js-flags=--jitless"
    assert "--use-angle=vulkan" in browser.chromium_args()
    with pytest.raises(ValueError, match="unknown WebGL renderer"):
        webgl.flags("nope")


def _vendor_file(directory, name, library):
    (directory / name).write_text(json.dumps({"ICD": {"library_path": library}}), encoding="utf-8")


def test_gpu_egl_takes_the_vendor_file_that_is_not_mesas(tmp_path, monkeypatch):
    _vendor_file(tmp_path, "50_mesa.json", "libEGL_mesa.so.0")
    _vendor_file(tmp_path, "10_gpu.json", "libEGL_gpu.so.0")
    assert webgl.egl_vendor_file(tmp_path) == tmp_path / "10_gpu.json"
    given = tmp_path / "given" / "y.json"
    given.parent.mkdir()
    _vendor_file(given.parent, "y.json", "libEGL_other.so.0")
    monkeypatch.setenv(webgl.EGL_VENDOR_FILE_ENV, str(given))
    assert webgl.egl_vendor_file(tmp_path) == given
    assert webgl.environment("gpu-egl") == {"__EGL_VENDOR_LIBRARY_FILENAMES": str(given)}
    assert webgl.environment("llvmpipe") == {}
    assert webgl.environment("gpu-vulkan") == {}


def test_gpu_egl_without_a_vendor_file_fails_clearly(tmp_path):
    _vendor_file(tmp_path, "50_mesa.json", "libEGL_mesa.so.0")
    with pytest.raises(FileNotFoundError, match="SWB_EGL_VENDOR_FILE"):
        webgl.egl_vendor_file(tmp_path)


def test_swb_on_llvmpipe_takes_mesas_vendor_file(tmp_path, monkeypatch):
    _vendor_file(tmp_path, "10_gpu.json", "libEGL_gpu.so.0")
    _vendor_file(tmp_path, "50_mesa.json", "libEGL_mesa.so.0")
    env = webgl.swb_llvmpipe_environment(tmp_path)
    assert env == {
        "__EGL_VENDOR_LIBRARY_FILENAMES": str(tmp_path / "50_mesa.json"),
        "LIBGL_ALWAYS_SOFTWARE": "1",
        "LP_NUM_THREADS": "2",
    }
    given = tmp_path / "other.json"
    _vendor_file(tmp_path, "other.json", "libEGL_mesa.so.0")
    monkeypatch.setenv(webgl.TEST_EGL_VENDOR_FILE_ENV, str(given))
    assert webgl.mesa_vendor_file(tmp_path) == given


def test_swb_on_llvmpipe_without_mesa_fails_clearly(tmp_path, monkeypatch):
    _vendor_file(tmp_path, "10_gpu.json", "libEGL_gpu.so.0")
    with pytest.raises(FileNotFoundError, match="SWB_TEST_EGL_VENDOR_FILE"):
        webgl.mesa_vendor_file(tmp_path)
    monkeypatch.setenv(webgl.TEST_EGL_VENDOR_FILE_ENV, str(tmp_path / "missing.json"))
    with pytest.raises(FileNotFoundError, match="not a file"):
        webgl.mesa_vendor_file(tmp_path)


def test_a_missing_vendor_file_in_the_environment_fails(tmp_path, monkeypatch):
    monkeypatch.setenv(webgl.EGL_VENDOR_FILE_ENV, str(tmp_path / "missing.json"))
    with pytest.raises(FileNotFoundError, match="not a file"):
        webgl.egl_vendor_file(tmp_path)


def test_a_renderer_that_fell_back_to_swiftshader_fails():
    swiftshader = "ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero)), SwiftShader driver)"
    llvmpipe = "ANGLE (Mesa, llvmpipe (LLVM 19.1.7 256 bits), OpenGL ES 3.2)"
    gpu = "ANGLE (Vendor, Some GPU/PCIe/SSE2, OpenGL ES 3.2)"
    webgl.check_renderer("swiftshader", swiftshader)
    webgl.check_renderer("llvmpipe", llvmpipe)
    webgl.check_renderer("gpu-egl", gpu)
    webgl.check_renderer("gpu-vulkan", gpu)
    for name, renderer in [
        ("gpu-egl", swiftshader),
        ("gpu-egl", llvmpipe),
        ("gpu-vulkan", swiftshader),
        ("llvmpipe", swiftshader),
        ("swiftshader", gpu),
        ("gpu-egl", "no webgl2"),
    ]:
        with pytest.raises(RuntimeError, match=f"--webgl {name}"):
            webgl.check_renderer(name, renderer)


def test_the_option_is_accepted_before_and_after_the_command():
    parser = cli.build_parser()
    assert parser.parse_args(["--webgl", "llvmpipe", "probe", "x.json"]).webgl == "llvmpipe"
    assert parser.parse_args(["probe", "x.json", "--webgl", "gpu-egl"]).webgl == "gpu-egl"
    assert parser.parse_args(["probe", "x.json"]).webgl is None
    with pytest.raises(SystemExit):
        parser.parse_args(["probe", "x.json", "--webgl", "nope"])
