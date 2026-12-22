"""The WebGL renderers of headless Chromium (M23 step 1b): the flags and the
environment of each, and a query that reads the renderer string that a page
sees.

The global option `--webgl NAME` selects one row. The rows are those of the
measurements of 2026-12-20 (docs/testing.md "Renderers and times of the voxel
game"). The tools name no GPU vendor: `gpu-egl` takes the EGL vendor file that is
not Mesa's from the glvnd directory, or the one that `SWB_EGL_VENDOR_FILE` names.
"""

import json
import os
from pathlib import Path

WEBGL_ENV = "SWB_WEBGL"
"""Set by the global option `--webgl NAME`."""

EGL_VENDOR_FILE_ENV = "SWB_EGL_VENDOR_FILE"
"""A vendor file for `gpu-egl`, instead of the search in `EGL_VENDOR_DIR`."""

EGL_VENDOR_DIR = Path("/usr/share/glvnd/egl_vendor.d")

EGL_FLAGS = ["--use-gl=angle", "--use-angle=gl-egl", "--ignore-gpu-blocklist"]
"""ANGLE on EGL and OpenGL ES, as swb's planned path (glvnd picks the driver)."""

RENDERERS: dict[str, list[str]] = {
    "swiftshader": [],
    "gpu-vulkan": ["--use-angle=vulkan", "--enable-features=Vulkan", "--ignore-gpu-blocklist"],
    "gpu-egl": EGL_FLAGS,
    "llvmpipe": EGL_FLAGS,
}
"""The names and the Chromium flags of each. `swiftshader` is Chromium's default
(no flags). `llvmpipe` is the EGL path with Mesa's software driver."""

PROBE_JS = """(() => {
  const gl = document.createElement('canvas').getContext('webgl2');
  if (!gl) return 'no webgl2';
  const e = gl.getExtension('WEBGL_debug_renderer_info');
  return e ? gl.getParameter(e.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER);
})()"""
"""Evaluated in a page: the renderer string that the page sees."""


def selected() -> str | None:
    """The renderer of `--webgl`, or None."""
    name = os.environ.get(WEBGL_ENV)
    return name or None


def flags(name: str | None) -> list[str]:
    """The Chromium flags of the renderer `name` (none for None)."""
    if name is None:
        return []
    if name not in RENDERERS:
        raise ValueError(f"unknown WebGL renderer {name!r}; choose from {', '.join(RENDERERS)}")
    return list(RENDERERS[name])


def egl_vendor_file(directory: Path = EGL_VENDOR_DIR) -> Path:
    """The EGL vendor file of the GPU's own driver: `SWB_EGL_VENDOR_FILE`, else the file
    of `directory` that is not Mesa's (the name does not contain `mesa`; the only one,
    else the first in name order). Raises FileNotFoundError when there is none, or
    when `SWB_EGL_VENDOR_FILE` names a file that does not exist."""
    given = os.environ.get(EGL_VENDOR_FILE_ENV)
    if given:
        path = Path(given)
        if not path.is_file():
            raise FileNotFoundError(f"{EGL_VENDOR_FILE_ENV} names {given}, which is not a file")
        return path
    found = sorted(path for path in directory.glob("*.json") if not _is_mesa(path))
    if not found:
        raise FileNotFoundError(
            f"no non-Mesa EGL vendor file in {directory}; set {EGL_VENDOR_FILE_ENV}"
        )
    return found[0]


TEST_EGL_VENDOR_FILE_ENV = "SWB_TEST_EGL_VENDOR_FILE"
"""A vendor file of Mesa's EGL for swb's GPU process, instead of the search in
`EGL_VENDOR_DIR` (the same variable as the Rust tests' `GpuHost::for_tests`)."""


def mesa_vendor_file(directory: Path = EGL_VENDOR_DIR) -> Path:
    """The EGL vendor file of Mesa (llvmpipe): `SWB_TEST_EGL_VENDOR_FILE`, else the first
    file of `directory` in name order whose name or library is Mesa's. Raises
    FileNotFoundError when there is none."""
    given = os.environ.get(TEST_EGL_VENDOR_FILE_ENV)
    if given:
        path = Path(given)
        if not path.is_file():
            raise FileNotFoundError(
                f"{TEST_EGL_VENDOR_FILE_ENV} names {given}, which is not a file"
            )
        return path
    found = sorted(path for path in directory.glob("*.json") if _is_mesa(path))
    if not found:
        raise FileNotFoundError(
            f"no EGL vendor file of Mesa in {directory}; set {TEST_EGL_VENDOR_FILE_ENV}"
        )
    return found[0]


def swb_llvmpipe_environment(directory: Path = EGL_VENDOR_DIR) -> dict[str, str]:
    """The environment of an swb with WebGL whose GPU process must run on llvmpipe only (as
    `just test-webgl` and `GpuHost::for_tests`): Mesa's vendor file, the software renderer
    and two llvmpipe threads. The GPU process inherits it from the browser."""
    return {
        "__EGL_VENDOR_LIBRARY_FILENAMES": str(mesa_vendor_file(directory)),
        "LIBGL_ALWAYS_SOFTWARE": "1",
        "LP_NUM_THREADS": "2",
    }


def _is_mesa(path: Path) -> bool:
    """True if the vendor file's name or its library is Mesa's."""
    try:
        library = str(json.loads(path.read_text(encoding="utf-8"))["ICD"]["library_path"])
    except (OSError, ValueError, KeyError, TypeError):
        library = ""
    return "mesa" in path.name.lower() or "mesa" in library.lower()


def check_renderer(name: str, renderer: str) -> None:
    """Raises RuntimeError when `renderer`, the string that a page saw, is not what the
    renderer `name` asks for. Chromium falls back to SwiftShader without an error when
    a driver is missing, and the results would then carry the wrong name."""
    text = renderer.lower()
    if name == "swiftshader":
        matches = "swiftshader" in text
    elif name == "llvmpipe":
        matches = "llvmpipe" in text
    else:
        matches = text != "no webgl2" and "swiftshader" not in text and "llvmpipe" not in text
    if not matches:
        raise RuntimeError(f"--webgl {name}: the page's WebGL renderer is {renderer!r}")


def environment(name: str | None) -> dict[str, str]:
    """The environment variables that the renderer `name` needs, added to Chromium's
    environment. `gpu-egl` selects the vendor file of the GPU, so that glvnd does not
    pick Mesa."""
    if name == "gpu-egl":
        return {"__EGL_VENDOR_LIBRARY_FILENAMES": str(egl_vendor_file())}
    return {}
