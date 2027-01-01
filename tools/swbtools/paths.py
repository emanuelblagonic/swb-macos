"""Locations of repository files that the tools read and write."""

import os
from pathlib import Path


def _is_repo_root(path: Path) -> bool:
    return (path / "Cargo.toml").is_file() and (path / "tools" / "pyproject.toml").is_file()


def repo_root() -> Path:
    """Returns the root of the swb repository.

    The environment variable `SWB_ROOT` overrides the search. Otherwise the
    search starts at this file (editable install), then at the current
    directory, and goes up until it finds `Cargo.toml` and
    `tools/pyproject.toml`.
    """
    override = os.environ.get("SWB_ROOT")
    if override:
        return Path(override).resolve()
    for start in (Path(__file__).resolve(), Path.cwd().resolve()):
        for candidate in (start, *start.parents):
            if _is_repo_root(candidate):
                return candidate
    raise RuntimeError("cannot find the swb repository root; set SWB_ROOT")


def fixtures_dir() -> Path:
    """Returns `fixtures/`."""
    return repo_root() / "fixtures"


def pages_dir() -> Path:
    """Returns `fixtures/pages/`, which holds one directory per page fixture."""
    return fixtures_dir() / "pages"


def fixture_dir(name: str) -> Path:
    """Returns the directory of the page fixture `name`."""
    if not name or "/" in name or name.startswith("."):
        raise ValueError(f"invalid fixture name {name!r}")
    return pages_dir() / name


def js_fixtures_dir() -> Path:
    """Returns `fixtures/js/`: page fixtures captured with JavaScript on. The
    directory is git-ignored because the fixtures contain the sites' scripts."""
    return fixtures_dir() / "js"


def js_fixture_dir(name: str) -> Path:
    """Returns the directory of the JavaScript fixture `name`."""
    if not name or "/" in name or name.startswith("."):
        raise ValueError(f"invalid fixture name {name!r}")
    return js_fixtures_dir() / name


def fixture_directory(name: str, javascript: bool) -> Path:
    """Returns the directory of the JavaScript fixture `name` with
    `javascript`, else of the page fixture `name`."""
    return js_fixture_dir(name) if javascript else fixture_dir(name)


NO_SHARED_WORKER_ENV = "SWB_NO_SHARED_WORKER"
"""Set (to `1`) by the global option `--no-shared-worker`: Chromium runs
without `window.SharedWorker`, as swb does (M8 feature 11)."""


def no_shared_worker() -> bool:
    """True if Chromium runs without `SharedWorker` (`--no-shared-worker`)."""
    return os.environ.get(NO_SHARED_WORKER_ENV) == "1"


NO_INTL_ENV = "SWB_NO_INTL"
"""Set (to `1`) by the global option `--no-intl`: Chromium runs without
`window.Intl`, as swb does."""


def no_intl() -> bool:
    """True if Chromium runs without `Intl` (`--no-intl`)."""
    return os.environ.get(NO_INTL_ENV) == "1"


JS_ROUTES_ENV = "SWB_JS_ROUTES"
"""Set by the global option `--js-route REGEX=URL` (repeatable; the routes are joined by a line
feed): `reference --js` and `compare --js` send the requests that match to a local server, in
Chromium (`replay --live-route`) and in swb (`--replay-route`), for a page with a live stream
(M16 step 3c)."""


def js_routes() -> list[str]:
    """The routes of `--js-route`, as `REGEX=URL` texts."""
    return [line for line in os.environ.get(JS_ROUTES_ENV, "").split("\n") if line]


def variant() -> str:
    """The suffix of the output directories of `--no-shared-worker`,
    `--no-intl` and `--js-route` runs (empty without the options), so that
    they do not replace the standard output."""
    return (
        ("-legacy" if no_shared_worker() else "")
        + ("-nointl" if no_intl() else "")
        + ("-routed" if js_routes() else "")
    )


def scale_suffix(scale: float, width_only: bool = False) -> str:
    """The suffix of the references and output directories of `--scale` runs: empty at
    scale 1 (the paths of the scale-1 runs stay as they are), else `-x1.25`; with
    `--width-only` (the CSS viewport of the zoom at scale 1) `-w1.25`."""
    if scale == 1:
        return ""
    return f"-{'w' if width_only else 'x'}{scale:g}"


def js_reference_dir(name: str, scale: float = 1.0, width_only: bool = False) -> Path:
    """Returns `out/js-reference/NAME/`: Chromium's output with JavaScript on
    for the JavaScript fixture `name` (local only, like the fixture). With
    `--no-shared-worker` or `--no-intl`: `out/js-reference-legacy/NAME/`,
    `out/js-reference-legacy-nointl/NAME/` and so on. With a `scale` other than
    1 (`reference --scale`): `out/js-reference-x1.25/NAME/` (`-w1.25` with `--width-only`)."""
    if not name or "/" in name or name.startswith("."):
        raise ValueError(f"invalid fixture name {name!r}")
    return out_dir() / f"js-reference{variant()}{scale_suffix(scale, width_only)}" / name


def scaled_reference_dir(name: str, scale: float, width_only: bool = False) -> Path:
    """Returns `out/reference-x1.25/NAME/`: Chromium's output for the page fixture `name` at
    a device scale factor other than 1. (The scale-1 reference is committed in the
    fixture's `reference/`; the scaled ones are generated and stay in `out/`.)"""
    if not name or "/" in name or name.startswith("."):
        raise ValueError(f"invalid fixture name {name!r}")
    return out_dir() / f"reference{scale_suffix(scale, width_only)}" / name


def js_scores_file() -> Path:
    """Returns `out/js-scores.json`: the scores of `compare --js`."""
    return out_dir() / "js-scores.json"


def fonts_conf() -> Path:
    """Returns the fontconfig file with the bundled test fonts."""
    return fixtures_dir() / "fonts" / "fonts.conf"


def scores_file() -> Path:
    """Returns `fixtures/scores.json`."""
    return fixtures_dir() / "scores.json"


def layout_tests_dir() -> Path:
    """Returns `tests/layout/`."""
    return repo_root() / "tests" / "layout"


def out_dir() -> Path:
    """Returns `out/`, the directory for generated output (not in git)."""
    return repo_root() / "out"


def use_repo_tmp() -> None:
    """Makes `tmp/` of the repository the directory for temporary files of this process and of
    those that it starts (Chromium's profiles), as the justfile does: `/tmp` is in memory on
    the development machine. A `TMPDIR` that is set wins."""
    tmp = repo_root() / "tmp"
    if "TMPDIR" not in os.environ and tmp.is_dir():
        os.environ["TMPDIR"] = str(tmp)
