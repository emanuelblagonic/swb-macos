"""`swbtools wpt` (`just wpt`): runs a subset of the web platform tests in swb or Chromium.

The tests are in a checkout outside the repository (`out/wpt`, pinned by the
`justfile`, as test262). `tools/wpt/subset.json` names the files of each set:
only `.any.js` files, which run in a page and in a dedicated worker. A server
on 127.0.0.1 (a secure context) serves the checkout and makes the two pages of
each file: `NAME.any.html` and `NAME.any.worker.html`, as the server of the
web platform tests does. The server handlers of the tests (`.py`) do not run.

`tools/wpt/scores.json` has the number of tests that pass in swb, per file and
scope. A lower number is a failure; `--update` writes the file. `--chromium`
runs Chromium, whose results are the reference of `--diff`. Not part of `just check`.
"""

import asyncio
import json
import logging
import posixpath
import re
import subprocess
import threading
from collections.abc import Iterator, Sequence
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from dataclasses import dataclass
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

from playwright.async_api import BrowserContext, Error

from swbtools import browser, paths, swb

log = logging.getLogger(__name__)

SCOPES = ("window", "worker")

SETTLE_MS = 60_000
"""Page time of a run in swb: the harness ends a test file after 10 s, or 60 s
with `META: timeout=long`. The clock is virtual, so idle time costs nothing."""

TIMEOUT_S = 120
"""Real time after which a run in swb is stopped."""

CHROMIUM_TIMEOUT_MS = 65_000

JOBS = 8

RESULT = "__wpt_result"

REPORT_JS = f"""setup({{output: false}});
add_completion_callback((tests, status) => {{
  window.{RESULT} = JSON.stringify({{
    status: status.status,
    message: status.message,
    tests: tests.map((t) => [t.name, t.status, t.message]),
  }});
}});
"""
"""Our `/resources/testharnessreport.js`: keeps the results in the page."""

_META = re.compile(r"^// META: (\w+)=(.*)$", re.MULTILINE)

_SCOPE_GLOBALS = {
    "window": {"window"},
    "worker": {"worker", "dedicatedworker"},
}


@dataclass(frozen=True)
class Outcome:
    """The result of one test page: the name, the status (0: pass) and the
    message of each test, or an error (a crash, no result in time)."""

    tests: tuple[tuple[str, int, str], ...] = ()
    error: str = ""

    @property
    def passed(self) -> int:
        return sum(1 for _, status, _ in self.tests if status == 0)

    def names(self) -> set[str]:
        """The names of the tests that pass."""
        return {name for name, status, _ in self.tests if status == 0}


def parse_outcome(text: str | None) -> Outcome:
    """Reads the JSON text that `REPORT_JS` leaves in the page."""
    if not text:
        return Outcome(error="no result")
    data = json.loads(text)
    tests = tuple((name, status, message or "") for name, status, message in data["tests"])
    # 0: OK, 1: an error outside the tests, 2: a timeout, 3: a precondition.
    status, message = data["status"], data["message"] or "no message"
    error = "" if status == 0 else f"harness status {status}: {message}"
    return Outcome(tests, error)


def metas(source: str, name: str) -> list[str]:
    """The values of the `// META: name=value` lines of a test file."""
    return [value.strip() for key, value in _META.findall(source) if key == name]


def runs_in(source: str, scope: str) -> bool:
    """Whether a test file asks for `scope` (the default is both)."""
    values = metas(source, "global")
    if not values:
        return True
    names = {name.strip() for value in values for name in value.split(",")}
    return bool(names & _SCOPE_GLOBALS[scope])


def scope_global(scope: str) -> str:
    """The `GLOBAL` object that the tests ask for their scope."""
    window = "true" if scope == "window" else "false"
    worker = "false" if scope == "window" else "true"
    return (
        f"self.GLOBAL = {{isWindow: () => {window}, isWorker: () => {worker}, "
        "isShadowRealm: () => false};"
    )


def page_head(source: str) -> str:
    """The start of both pages of a test file. The harness reads its time
    limit from the `timeout` element."""
    long = "long" in metas(source, "timeout")
    timeout = '<meta name="timeout" content="long">\n' if long else ""
    return f"<!doctype html>\n<meta charset=utf-8>\n{timeout}"


def window_page(source: str, file_name: str) -> str:
    """The page that runs a `.any.js` file in the window."""
    scripts = [
        "/resources/testharness.js",
        "/resources/testharnessreport.js",
        *metas(source, "script"),
        file_name,
    ]
    tags = "\n".join(f'<script src="{url}"></script>' for url in scripts)
    return (
        f"{page_head(source)}<script>{scope_global('window')}</script>\n"
        f"<div id=log></div>\n{tags}\n"
    )


def worker_page(source: str, file_name: str) -> str:
    """The page that runs a `.any.js` file in a dedicated worker."""
    script = file_name.removesuffix(".js") + ".worker.js"
    return (
        f"{page_head(source)}"
        "<script src=/resources/testharness.js></script>\n"
        "<script src=/resources/testharnessreport.js></script>\n<div id=log></div>\n"
        f'<script>fetch_tests_from_worker(new Worker("{script}"));</script>\n'
    )


def worker_script(source: str, file_name: str) -> str:
    """The script of the worker of `worker_page`."""
    imports = ["/resources/testharness.js", *metas(source, "script"), file_name]
    lines = "\n".join(f'importScripts("{url}");' for url in imports)
    return f"{scope_global('worker')}\n{lines}\ndone();\n"


def generated(directory: Path, path: str) -> tuple[str, str] | None:
    """The content type and text of a page or script that is made from a
    `.any.js` file, or None for a path that is a file of the checkout."""
    if path == "/resources/testharnessreport.js":
        return "text/javascript", REPORT_JS
    for suffix in (".any.worker.html", ".any.worker.js", ".any.html"):
        if not path.endswith(suffix):
            continue
        test = path.removesuffix(suffix) + ".any.js"
        file = directory / test.lstrip("/")
        if not file.is_file() or not file.resolve().is_relative_to(directory.resolve()):
            return None
        source = file.read_text("utf-8", errors="replace")
        name = posixpath.basename(test)
        if suffix == ".any.html":
            return "text/html", window_page(source, name)
        if suffix == ".any.worker.html":
            return "text/html", worker_page(source, name)
        return "text/javascript", worker_script(source, name)
    return None


def page_path(test: str, scope: str) -> str:
    """The URL path of the page of a test file (`a/b.any.js`) in a scope."""
    suffix = ".html" if scope == "window" else ".worker.html"
    return "/" + test.removesuffix(".js") + suffix


@contextmanager
def server(directory: Path) -> Iterator[str]:
    """Serves the checkout and the generated pages; yields the base URL."""

    class Handler(SimpleHTTPRequestHandler):
        def __init__(self, *args: Any) -> None:
            super().__init__(*args, directory=str(directory))

        def log_message(self, *args: Any) -> None:
            log.debug("server: %s", args)

        def do_GET(self) -> None:
            made = generated(directory, self.path.partition("?")[0])
            if made is None:
                super().do_GET()
                return
            kind, text = made
            body = text.encode("utf-8")
            self.send_response(200)
            self.send_header("Content-Type", f"{kind}; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    listener = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=listener.serve_forever, daemon=True)
    thread.start()
    try:
        yield f"http://127.0.0.1:{listener.server_port}"
    finally:
        listener.shutdown()
        listener.server_close()
        thread.join()


def read_subset(file: Path) -> dict[str, list[str]]:
    """Reads the sets of `subset.json`: a name and its file patterns."""
    return json.loads(file.read_text("utf-8"))


def select(directory: Path, patterns: Sequence[str]) -> list[str]:
    """The `.any.js` files that match `patterns` (globs relative to the
    checkout; a pattern with `!` in front removes files)."""
    chosen: set[str] = set()
    for pattern in patterns:
        files = {str(f.relative_to(directory)) for f in directory.glob(pattern.lstrip("!"))}
        if pattern.startswith("!"):
            chosen -= files
        else:
            chosen |= files
    return sorted(name for name in chosen if name.endswith(".any.js"))


def run_swb(binary: Path, url: str) -> Outcome:
    """Runs one test page in swb."""
    command = [str(binary), "--headless", "--js", "--virtual-time"]
    command += ["--settle-ms", str(SETTLE_MS), "--eval", f"window.{RESULT} || null", url]
    try:
        run = subprocess.run(
            command, capture_output=True, text=True, timeout=TIMEOUT_S, check=False
        )
    except subprocess.TimeoutExpired:
        return Outcome(error=f"swb did not end in {TIMEOUT_S} s")
    lines = run.stdout.strip().splitlines()
    if run.returncode != 0 or not lines:
        last = (run.stderr.strip().splitlines() or ["no output"])[-1]
        return Outcome(error=f"swb exited with status {run.returncode}: {last}")
    try:
        answer = json.loads(lines[-1])
        if "error" in answer:
            return Outcome(error=f"swb: {answer['error']}")
        return parse_outcome(answer["value"])
    except (ValueError, KeyError, TypeError):
        return Outcome(error=f"swb printed no result: {lines[-1][:80]}")


async def _chromium_page(context: BrowserContext, limit: asyncio.Semaphore, url: str) -> Outcome:
    """Runs one test page in a Chromium page of its own: one test file of the
    streams crashes the renderer of Chromium 148."""
    async with limit:
        page = await context.new_page()
        crashed = asyncio.Event()
        page.on("crash", lambda _: crashed.set())

        async def result() -> str:
            await page.goto(url)
            handle = await page.wait_for_function(f"window.{RESULT}", timeout=CHROMIUM_TIMEOUT_MS)
            return await handle.json_value()

        # A wait in a crashed page ends only at its timeout.
        waits = [asyncio.create_task(result()), asyncio.create_task(crashed.wait())]
        try:
            await asyncio.wait(waits, return_when=asyncio.FIRST_COMPLETED)
            if crashed.is_set():
                return Outcome(error="the page crashed")
            return parse_outcome(waits[0].result())
        except Error as error:
            return Outcome(error=str(error).splitlines()[0])
        finally:
            for wait in waits:
                wait.cancel()
            await asyncio.gather(*waits, return_exceptions=True)
            # `close` of a crashed page does not return.
            closing = asyncio.create_task(page.close())
            await asyncio.wait([closing], timeout=2)


async def _run_chromium(urls: Sequence[str]) -> list[Outcome]:
    limit = asyncio.Semaphore(JOBS)
    async with browser.session(browser.PAGE_VIEWPORT, False, True) as (_, context, _):
        return await asyncio.gather(*(_chromium_page(context, limit, url) for url in urls))


Key = tuple[str, str]
"""A test file and a scope."""


def run_all(directory: Path, keys: Sequence[Key], binary: Path | None) -> dict[Key, Outcome]:
    """Runs the test pages in swb, or in Chromium if `binary` is None."""
    with server(directory) as base:
        urls = [base + page_path(test, scope) for test, scope in keys]
        if binary is None:
            outcomes = asyncio.run(_run_chromium(urls))
        else:
            with ThreadPoolExecutor(JOBS) as pool:
                outcomes = list(pool.map(lambda url: run_swb(binary, url), urls))
    return dict(zip(keys, outcomes, strict=True))


def results_json(outcomes: dict[Key, Outcome]) -> dict[str, Any]:
    """The results as JSON data: test file, scope, then the tests and the error."""
    data: dict[str, Any] = {}
    for (test, scope), outcome in sorted(outcomes.items()):
        data.setdefault(test, {})[scope] = {"tests": outcome.tests, "error": outcome.error}
    return data


def read_results(file: Path) -> dict[Key, Outcome]:
    """Reads a file that `results_json` made; empty if it does not exist."""
    if not file.is_file():
        return {}
    return {
        (test, scope): Outcome(tuple(tuple(t) for t in value["tests"]), value["error"])
        for test, scopes in json.loads(file.read_text("utf-8")).items()
        for scope, value in scopes.items()
    }


Scores = dict[str, dict[str, int]]
"""Per test file and scope, the number of tests that pass."""


def merge_scores(old: Scores, outcomes: dict[Key, Outcome]) -> Scores:
    """`old` with the numbers of `outcomes`."""
    merged = {test: dict(scopes) for test, scopes in old.items()}
    for (test, scope), outcome in outcomes.items():
        merged.setdefault(test, {})[scope] = outcome.passed
    return {test: dict(sorted(merged[test].items())) for test in sorted(merged)}


def drops(old: Scores, outcomes: dict[Key, Outcome]) -> list[str]:
    """One line per file and scope where fewer tests pass than in `old`."""
    lines = []
    for (test, scope), outcome in sorted(outcomes.items()):
        before = old.get(test, {}).get(scope, 0)
        if outcome.passed < before:
            lines.append(f"{test} ({scope}): {outcome.passed} tests pass, {before} before")
    return lines


def report(outcomes: dict[Key, Outcome], reference: dict[Key, Outcome], diff: bool) -> str:
    """One line per test page: the tests that pass in swb, the tests, and the
    tests that pass in Chromium. With `diff`, also the tests that pass in
    Chromium and not here."""
    lines = []
    for key, outcome in sorted(outcomes.items()):
        other = reference.get(key)
        chromium = "" if other is None else f", Chromium {other.passed}"
        error = f"  [{outcome.error[:160]}]" if outcome.error else ""
        count = f"{outcome.passed}/{len(outcome.tests)}{chromium}"
        lines.append(f"{key[0]} ({key[1]}): {count}{error}")
        if diff and other is not None:
            messages = {name: message for name, _, message in outcome.tests}
            for name in sorted(other.names() - outcome.names()):
                message = " ".join(messages.get(name, "did not run").split())
                lines.append(f"    - {name}: {message[:200]}")
    return "\n".join(lines)


def wpt(
    sets: Sequence[str],
    directory: Path | None,
    chromium: bool,
    scopes: Sequence[str],
    update: bool,
    diff: bool,
    swb_path: Path | None,
) -> int:
    """Runs the command. `sets` are names of `subset.json` or file patterns
    (default: all sets). Returns 1 if fewer tests pass than in `scores.json`."""
    root = paths.repo_root()
    directory = directory or root / "out" / "wpt"
    if not (directory / "resources" / "testharness.js").is_file():
        log.error("%s has no web platform tests; run `just wpt`", directory)
        return 2
    subset = read_subset(root / "tools" / "wpt" / "subset.json")
    tests: set[str] = set()
    for name in sets or list(subset):
        found = select(directory, subset.get(name, [name]))
        if not found:
            log.error("%r is not a set of subset.json and matches no .any.js file", name)
            return 2
        tests.update(found)
    keys = [
        (test, scope)
        for test in sorted(tests)
        for scope in scopes
        if runs_in((directory / test).read_text("utf-8", errors="replace"), scope)
    ]
    if not keys:
        log.error("no file of the selection runs in the scope %s", ", ".join(scopes))
        return 2
    binary = None
    if not chromium:
        binary = swb.find_swb(swb_path)
        if binary is None:
            log.error("swb binary not found; build it or pass --swb PATH")
            return 2
    outcomes = run_all(directory, keys, binary)

    results_dir = root / "out" / "wpt-results"
    results_dir.mkdir(parents=True, exist_ok=True)
    results_file = results_dir / ("chromium.json" if chromium else "swb.json")
    merged = read_results(results_file) | outcomes
    results_file.write_text(json.dumps(results_json(merged), indent=1) + "\n", "utf-8")
    reference = {} if chromium else read_results(results_dir / "chromium.json")
    print(report(outcomes, reference, diff))
    passed = sum(outcome.passed for outcome in outcomes.values())
    total = sum(len(outcome.tests) for outcome in outcomes.values())
    expected = sum(reference[key].passed for key in outcomes if key in reference)
    note = f"; Chromium passes {expected}" if reference else ""
    print(f"{len(outcomes)} pages: {passed} of {total} tests pass{note}")
    if chromium:
        return 0

    scores_file = root / "tools" / "wpt" / "scores.json"
    scores: Scores = json.loads(scores_file.read_text("utf-8")) if scores_file.is_file() else {}
    if update:
        # A run of the whole subset also removes the files that left it.
        old = scores if sets or set(scopes) != set(SCOPES) else {}
        scores_file.write_text(json.dumps(merge_scores(old, outcomes), indent=1) + "\n", "utf-8")
        return 0
    dropped = drops(scores, outcomes)
    for line in dropped:
        print(f"FEWER: {line}")
    return 1 if dropped else 0
