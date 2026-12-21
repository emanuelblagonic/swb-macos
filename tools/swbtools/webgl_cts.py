"""`swbtools webgl-cts record` (`just webgl-cts-record`): records every shader compile and
program link that headless Chromium makes on the pages of `conformance2/glsl3` of the Khronos
WebGL conformance suite (M23 step 4a, ADR 0061 section 7).

The suite is a checkout outside the repository (`out/webgl-cts/WebGL`, pinned by the
`justfile`; `WEBGL_CTS_DIR` overrides). A local server serves `sdk/tests/`. Each page of
`00_test_list.txt` runs in Chromium with an init script (`webgl_cts_wrapper.js`) that records the
compiles and links, once with `--webgl swiftshader` and once with `--webgl llvmpipe` (the global
option is not used: the command sets both). The result is the data file
`crates/glsl/tests/data/khronos-glsl3.json`: the cases without duplicates, with the verdict of
each renderer. The verdicts are the reference of the shader checker's conformance score.
"""

import asyncio
import json
import logging
import os
import re
import subprocess
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from swbtools import browser, paths, webgl, wpt

log = logging.getLogger(__name__)

SUITE_URL = "https://github.com/KhronosGroup/WebGL"
TEST_DIR = "conformance2/glsl3"
LIST_FILE = "00_test_list.txt"
RENDERERS = ("swiftshader", "llvmpipe")
CTS_DIR_ENV = "WEBGL_CTS_DIR"
DATA_FILE = Path("crates/glsl/tests/data/khronos-glsl3.json")
LICENSE_FILE = Path("crates/glsl/tests/data/KHRONOS-WEBGL-LICENSE.txt")
"""Written next to the data file."""
STAGE_ORDER = {"vertex": 0, "fragment": 1}
"""The order of the shaders of a link."""
PAGE_TIMEOUT_MS = 60_000
READ_TIMEOUT_S = 5
JOBS = 4


def notice(commit: str) -> str:
    """The notice of the data file."""
    return (
        "The shaders are test shaders of the Khronos WebGL conformance suite "
        f"({SUITE_URL}, directory sdk/tests/{TEST_DIR}, commit {commit}), "
        "MIT license, Copyright The Khronos Group Inc.; the license text is in "
        "KHRONOS-WEBGL-LICENSE.txt. The verdicts were recorded in headless Chromium by "
        "`swbtools webgl-cts record`."
    )


_WRAPPER = Path(__file__).with_name("webgl_cts_wrapper.js")


# --- Classification and merge (no browser) ---


_PREFIX = re.compile(r"(?:[ \t]|/\*[^\n]*?\*/)*")
"""What may stand before `#version` (ADR 0061 section 2, measured): spaces, tabs and block
comments that end on line 1."""
_VERSION = re.compile(r"#[ \t]*version\b([^\n]*)")
_ANY_VERSION = re.compile(r"^(?:[ \t]|/\*.*?\*/)*#[ \t]*version\b", re.MULTILINE | re.DOTALL)


def language(source: str) -> str:
    """The language of a shader by the `#version` rule of ADR 0061 section 2: the text of a
    `#version` directive that is at the start of line 1 (`300 es`), else `100`. Chromium
    compiles a shader whose directive is anywhere else (a blank line, a line comment or a
    block comment that ends after line 1 before it, or code) as GLSL ES 1.00 after an error;
    `misplaced_version` marks these, so that the score expects the failure for that reason."""
    rest = source[_PREFIX.match(source).end() :]
    found = _VERSION.match(rest)
    if found is None:
        return "100"
    rest_of_line = re.sub(r"/\*.*?\*/|//.*", " ", found.group(1))
    return " ".join(rest_of_line.split())


def misplaced_version(source: str) -> bool:
    """Whether a `#version` directive occurs (at the start of a line, after white space and
    block comments), but not at the start of line 1."""
    rest = source[_PREFIX.match(source).end() :]
    return _VERSION.match(rest) is None and _ANY_VERSION.search(source) is not None


def first_error(log_text: str) -> str:
    """The first line of an info log that starts with `ERROR:` (empty when there is none)."""
    for line in log_text.splitlines():
        if line.strip().startswith("ERROR:"):
            return line.strip()
    return ""


@dataclass
class PageRecord:
    """What one page recorded in one renderer: the compiles and links of `window.__cts`, and
    how the page ended (`finished`: it called `notifyFinishedToHarness`; `error`: a crash or
    a script error of the recorder)."""

    compiles: list[dict[str, Any]] = field(default_factory=list)
    links: list[dict[str, Any]] = field(default_factory=list)
    finished: bool = False
    error: str = ""
    results: list[int] | None = None
    """`[pass, fail]` of the harness (`RESULTS`), when the page has it."""


def _verdict(entry: dict[str, Any], with_reflection: bool) -> dict[str, Any]:
    verdict = {"status": entry["status"], "log": entry["log"]}
    if with_reflection and "reflection" in entry:
        verdict["reflection"] = entry["reflection"]
    return verdict


def compile_differs(verdicts: dict[str, dict[str, Any]]) -> list[str]:
    """What differs between the renderers' verdicts of a compile: `status`, `first_error`."""
    if len(verdicts) < 2:
        return []
    values = list(verdicts.values())
    differs = []
    if len({v["status"] for v in values}) > 1:
        differs.append("status")
    if len({first_error(v["log"]) for v in values}) > 1:
        differs.append("first_error")
    return differs


def link_differs(verdicts: dict[str, dict[str, Any]]) -> list[str]:
    """What differs between the renderers' verdicts of a link: `status`, `log` (the whole
    text)."""
    if len(verdicts) < 2:
        return []
    values = list(verdicts.values())
    differs = []
    if len({v["status"] for v in values}) > 1:
        differs.append("status")
    if len({v["log"] for v in values}) > 1:
        differs.append("log")
    return differs


def merge(records: dict[str, dict[str, PageRecord]]) -> dict[str, Any]:
    """Merges the records (renderer, then page name) into the cases of the data file, without
    duplicates. A compile is the pair (stage, source); a link is the pair of its compiles (by
    index) and its bindings. `pages` lists the pages that made a case. `unstable` lists the
    renderers whose verdict of one case changed between two makings of it."""
    compiles: dict[tuple[str, str], dict[str, Any]] = {}
    links: dict[tuple[Any, ...], dict[str, Any]] = {}
    by_id: list[dict[str, Any]] = []

    def put(case: dict[str, Any], renderer: str, page: str, verdict: dict[str, Any]) -> None:
        if page not in case["pages"]:
            case["pages"].append(page)
        old = case["verdicts"].get(renderer)
        if old is None:
            case["verdicts"][renderer] = verdict
        elif (
            old["status"] != verdict["status"]
            or old["log"] != verdict["log"]
            or old.get("reflection") != verdict.get("reflection")
        ) and renderer not in case["unstable"]:
            case["unstable"].append(renderer)

    for renderer, pages in records.items():
        for page, record in pages.items():
            index: dict[int, int] = {}
            for i, c in enumerate(record.compiles):
                key = (c["stage"], c["source"])
                case = compiles.get(key)
                if case is None:
                    case = compiles[key] = {
                        "id": len(compiles),
                        "stage": c["stage"],
                        "language": language(c["source"]),
                        "source": c["source"],
                        "pages": [],
                        "verdicts": {},
                        "unstable": [],
                    }
                    by_id.append(case)
                    if misplaced_version(c["source"]):
                        case["misplaced_version"] = True
                put(case, renderer, page, _verdict(c, False))
                index[i] = case["id"]
            for link in record.links:
                ids = sorted(
                    (index[i] for i in link["shaders"] if i in index),
                    key=lambda i: (STAGE_ORDER.get(by_id[i]["stage"], 2), i),
                )
                bindings = dict(sorted(link["bindings"].items()))
                key = (tuple(ids), tuple(bindings.items()))
                case = links.get(key)
                if case is None:
                    case = links[key] = {
                        "id": len(links),
                        "shaders": ids,
                        "bindings": bindings,
                        "pages": [],
                        "verdicts": {},
                        "unstable": [],
                    }
                put(case, renderer, page, _verdict(link, True))
    return {
        "compiles": [_finish_case(c, compile_differs) for c in compiles.values()],
        "links": [_finish_case(c, link_differs) for c in links.values()],
    }


def _finish_case(case: dict[str, Any], differ: Any) -> dict[str, Any]:
    """Flattens the verdicts to one member per renderer and adds the marks."""
    out = {k: v for k, v in case.items() if k not in ("verdicts", "unstable")}
    out["pages"] = sorted(case["pages"])
    for renderer in RENDERERS:
        out[renderer] = case["verdicts"].get(renderer)
    present = {r: v for r, v in case["verdicts"].items()}
    out["differs"] = differ(present)
    if len(present) == 2 and "reflection" in next(iter(present.values())):
        reflections = [v.get("reflection") for v in present.values()]
        if reflections[0] != reflections[1]:
            out["reflection_differs"] = True
    missing = [r for r in RENDERERS if case["verdicts"].get(r) is None]
    if missing:
        out["missing_in"] = missing
    if case["unstable"]:
        out["unstable"] = case["unstable"]
    return out


def counts(
    data: dict[str, Any], pages: dict[str, dict[str, PageRecord]] | None = None
) -> dict[str, Any]:
    """The counts of a merged result: compiles by language, links, the cases that differ
    between the renderers, the compiles that fail on each renderer."""
    compiles = data["compiles"]
    result: dict[str, Any] = {
        "compiles": len(compiles),
        "compiles_es300": sum(1 for c in compiles if c["language"] == "300 es"),
        "compiles_es100": sum(1 for c in compiles if c["language"] == "100"),
        "compiles_other": sum(1 for c in compiles if c["language"] not in ("300 es", "100")),
        "links": len(data["links"]),
        "compiles_differ": sum(1 for c in compiles if c["differs"]),
        "links_differ": sum(1 for c in data["links"] if c["differs"]),
        "reflection_differs": sum(1 for c in data["links"] if c.get("reflection_differs")),
        "compiles_one_renderer": sum(1 for c in compiles if "missing_in" in c),
        "links_one_renderer": sum(1 for c in data["links"] if "missing_in" in c),
        "unstable": sum(1 for c in compiles + data["links"] if "unstable" in c),
    }
    for renderer in RENDERERS:
        failing = [c for c in compiles if c[renderer] is not None and not c[renderer]["status"]]
        result[f"compile_failures_{renderer}"] = len(failing)
        result[f"compile_failures_es300_{renderer}"] = sum(
            1 for c in failing if c["language"] == "300 es"
        )
        result[f"link_failures_{renderer}"] = sum(
            1 for c in data["links"] if c[renderer] is not None and not c[renderer]["status"]
        )
    return result


def data_text(header: dict[str, Any], merged: dict[str, Any]) -> str:
    """The text of the data file: compact JSON, the header on the first line and one case per
    line."""

    def lines(cases: list[dict[str, Any]]) -> str:
        return ",\n".join(json.dumps(c, separators=(",", ":"), ensure_ascii=False) for c in cases)

    head = json.dumps(header, separators=(",", ":"), ensure_ascii=False)
    return (
        head[:-1]
        + ',\n"compiles":[\n'
        + lines(merged["compiles"])
        + '\n],\n"links":[\n'
        + lines(merged["links"])
        + "\n]}\n"
    )


# --- The suite and the browser ---


def suite_dir() -> Path:
    """The checkout of the suite: `$WEBGL_CTS_DIR` or `out/webgl-cts/WebGL`."""
    given = os.environ.get(CTS_DIR_ENV)
    return Path(given) if given else paths.repo_root() / "out" / "webgl-cts" / "WebGL"


def page_names(tests: Path) -> list[str]:
    """The page file names of `00_test_list.txt` (a line may start with `--min-version N`)."""
    names = []
    for line in (tests / TEST_DIR / LIST_FILE).read_text("utf-8").splitlines():
        line = line.strip()
        if not line or line.startswith("#") or line.startswith("//"):
            continue
        names.append(line.split()[-1])
    return names


async def read_page(page: Any, record: PageRecord) -> bool:
    """Reads the results and the recorded cases from `page` into `record`, each query within
    `READ_TIMEOUT_S` (a page with an endless script does not answer). Returns False when the
    page did not answer; `record.error` says so."""
    try:
        record.results = await asyncio.wait_for(
            page.evaluate("typeof RESULTS === 'object' ? [RESULTS.pass, RESULTS.fail] : null"),
            READ_TIMEOUT_S,
        )
        text = await asyncio.wait_for(
            page.evaluate("JSON.stringify(window.__cts || null)"), READ_TIMEOUT_S
        )
    except TimeoutError:
        record.error = f"the page did not answer in {READ_TIMEOUT_S} s (hung)"
        return False
    data = json.loads(text)
    if data is None:
        record.error = "no recorder"
    else:
        record.compiles, record.links = data["compiles"], data["links"]
        if data.get("errors"):
            record.error = f"the recorder had {data['errors']} errors"
    return True


async def _run_page(context: Any, limit: asyncio.Semaphore, url: str) -> tuple[PageRecord, bool]:
    """Runs one page; returns what it recorded and whether it timed out."""
    async with limit:
        page = await context.new_page()
        crashed = asyncio.Event()
        page.on("crash", lambda _: crashed.set())
        record = PageRecord()
        timed_out = False
        try:
            await page.goto(url, wait_until="commit", timeout=PAGE_TIMEOUT_MS)
            waiter = asyncio.create_task(
                page.wait_for_function(
                    "window._didNotifyFinishedToHarness === true", timeout=PAGE_TIMEOUT_MS
                )
            )
            gone = asyncio.create_task(crashed.wait())
            await asyncio.wait([waiter, gone], return_when=asyncio.FIRST_COMPLETED)
            if crashed.is_set():
                record.error = "the page crashed"
            elif waiter.done() and waiter.exception() is None:
                record.finished = True
            else:
                timed_out = True
            for task in (waiter, gone):
                task.cancel()
            await asyncio.gather(waiter, gone, return_exceptions=True)
            if not crashed.is_set():
                timed_out = not await read_page(page, record) or timed_out
        except Exception as error:
            record.error = str(error).splitlines()[0] if str(error) else type(error).__name__
        finally:
            closing = asyncio.create_task(page.close())
            await asyncio.wait([closing], timeout=2)
        return record, timed_out


async def _record_renderer(
    name: str, base: str, pages: list[str]
) -> tuple[dict[str, PageRecord], list[str], str, str]:
    """Runs all pages in one renderer; returns the records, the names of the pages that
    timed out, the Chromium version and the renderer string."""
    os.environ[webgl.WEBGL_ENV] = name
    async with browser.session(browser.PAGE_VIEWPORT, False, True, offline=True) as (
        chromium,
        context,
        _,
    ):
        await context.add_init_script(_WRAPPER.read_text("utf-8"))
        limit = asyncio.Semaphore(JOBS)
        results = await asyncio.gather(
            *(_run_page(context, limit, f"{base}/{TEST_DIR}/{page}") for page in pages)
        )
        version, renderer = chromium.version, browser.RENDERER or ""
    records = {page: record for page, (record, _) in zip(pages, results, strict=True)}
    timed_out = [page for page, (_, late) in zip(pages, results, strict=True) if late]
    return records, timed_out, version, renderer


def _commit(tests: Path) -> str:
    """The commit of the checkout (`unknown` when it is not a git checkout)."""
    run = subprocess.run(
        ["git", "-C", str(tests), "rev-parse", "HEAD"], capture_output=True, text=True, check=False
    )
    return run.stdout.strip() if run.returncode == 0 else "unknown"


def record(out: Path | None, directory: Path | None) -> int:
    """Records the suite in both renderers and writes the data file (`out`, default
    `DATA_FILE` in the repository)."""
    tests = (directory or suite_dir()) / "sdk" / "tests"
    if not (tests / TEST_DIR / LIST_FILE).is_file():
        log.error("no suite in %s; `just webgl-cts-record` makes the checkout", tests)
        return 1
    license_text = (tests.parent.parent / "LICENSE.txt").read_text("utf-8")
    pages = page_names(tests)
    records: dict[str, dict[str, PageRecord]] = {}
    late: dict[str, list[str]] = {}
    renderers: dict[str, str] = {}
    version = ""
    with wpt.server(tests) as base:
        for name in RENDERERS:
            records[name], late[name], version, renderers[name] = asyncio.run(
                _record_renderer(name, base, pages)
            )
            log.warning("%s: %d pages, %d timed out", name, len(pages), len(late[name]))
    merged = merge(records)
    summary = counts(merged)
    failed = {
        name: [p for p, r in recs.items() if r.error or not r.finished]
        for name, recs in records.items()
    }
    commit = _commit(tests)
    header = {
        "suite": {"url": SUITE_URL, "commit": commit, "directory": f"sdk/tests/{TEST_DIR}"},
        "chromium": version,
        "renderers": renderers,
        "notice": notice(commit),
        "pages": len(pages),
        "not_finished": failed,
        "counts": summary,
    }
    target = out or paths.repo_root() / DATA_FILE
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(data_text(header, merged), "utf-8")
    licence = target.with_name(LICENSE_FILE.name)
    licence.write_text(license_text, "utf-8")
    failing = {
        name: {p: r.results for p, r in recs.items() if r.results and r.results[1]}
        for name, recs in records.items()
    }
    print(
        json.dumps(
            {"counts": summary, "not_finished": failed, "timed_out": late, "failing": failing},
            indent=1,
        )
    )
    print(f"wrote {target} ({target.stat().st_size} bytes)")
    return 0
