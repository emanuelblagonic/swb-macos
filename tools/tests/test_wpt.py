"""`swbtools wpt`: the generated pages, the file selection, the scores, and a
run of a small checkout with a stand-in for `testharness.js` in both browsers."""

import json
from pathlib import Path

import pytest

from swbtools import swb, wpt
from swbtools.wpt import Outcome

# The part of the harness that the generated pages use: each test runs at
# once, and the completion callbacks run after the load of the page.
HARNESS = """
const callbacks = [];
const tests = [];
function setup() {}
function add_completion_callback(f) { callbacks.push(f); }
function test(f, name) {
  let status = 0, message = null;
  try { f(); } catch (e) { status = 1; message = String(e); }
  tests.push({name, status, message});
}
if (self.document) {
  addEventListener("load", () => callbacks.forEach((f) => f(tests, {status: 0, message: null})));
}
"""

ANY_JS = """// META: title=a test
// META: global=window,worker
// META: script=helper.js
// META: script=/common/shared.js
test(() => { if (helper + shared !== 3) throw new Error("no scripts"); }, "the scripts ran");
test(() => { if (!GLOBAL.isWindow()) throw new Error("no window"); }, "the scope");
test(() => { if (!isSecureContext_()) throw new Error("not ready"); }, "fails");
"""


@pytest.fixture
def checkout(tmp_path: Path) -> Path:
    files = {
        "resources/testharness.js": HARNESS,
        "common/shared.js": "var shared = 2;",
        "a/b/one.any.js": ANY_JS,
        "a/b/helper.js": "var helper = 1;",
        "a/b/two.any.js": "// META: global=dedicatedworker\n",
        "a/b/page.html": "<p>a file of the checkout",
        "a/skip-me.any.js": "",
    }
    for name, text in files.items():
        (tmp_path / name).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / name).write_text(text, "utf-8")
    return tmp_path


def test_meta_lines_and_scopes():
    assert wpt.metas(ANY_JS, "script") == ["helper.js", "/common/shared.js"]
    assert wpt.metas(ANY_JS, "timeout") == []
    assert wpt.runs_in(ANY_JS, "window") and wpt.runs_in(ANY_JS, "worker")
    assert wpt.runs_in("", "window") and wpt.runs_in("", "worker")
    only_worker = "// META: global=dedicatedworker,sharedworker\n"
    assert not wpt.runs_in(only_worker, "window")
    assert wpt.runs_in(only_worker, "worker")
    assert not wpt.runs_in("// META: global=window,shadowrealm\n", "worker")


def test_the_selection_of_files(checkout: Path):
    assert wpt.select(checkout, ["a/**/*.any.js"]) == [
        "a/b/one.any.js",
        "a/b/two.any.js",
        "a/skip-me.any.js",
    ]
    assert wpt.select(checkout, ["a/**/*", "!a/skip*"]) == ["a/b/one.any.js", "a/b/two.any.js"]
    assert wpt.select(checkout, ["nothing/*"]) == []


def test_the_generated_files(checkout: Path):
    kind, page = wpt.generated(checkout, "/a/b/one.any.html")
    assert kind == "text/html"
    order = ["testharness.js", "testharnessreport.js", '"helper.js"', "shared.js", '"one.any.js"']
    positions = [page.index(name) for name in order]
    assert positions == sorted(positions)
    assert "timeout" not in page
    (checkout / "a/b/long.any.js").write_text("// META: timeout=long\n", "utf-8")
    for suffix in ("html", "worker.html"):
        _, page = wpt.generated(checkout, f"/a/b/long.any.{suffix}")
        assert '<meta name="timeout" content="long">' in page
    _, page = wpt.generated(checkout, "/a/b/one.any.worker.html")
    assert 'new Worker("one.any.worker.js")' in page
    kind, script = wpt.generated(checkout, "/a/b/one.any.worker.js")
    assert kind == "text/javascript"
    assert script.index("helper.js") < script.index("one.any.js") < script.index("done();")
    assert wpt.generated(checkout, "/a/b/page.html") is None
    assert wpt.generated(checkout, "/a/b/missing.any.html") is None
    assert wpt.generated(checkout / "a", "/../common/x.any.html") is None
    assert wpt.page_path("a/b/one.any.js", "window") == "/a/b/one.any.html"
    assert wpt.page_path("a/b/one.any.js", "worker") == "/a/b/one.any.worker.html"


def test_outcomes():
    text = json.dumps({"status": 0, "message": None, "tests": [["a", 0, None], ["b", 1, "bad"]]})
    outcome = wpt.parse_outcome(text)
    assert outcome == Outcome((("a", 0, ""), ("b", 1, "bad")))
    assert outcome.passed == 1 and outcome.names() == {"a"}
    assert wpt.parse_outcome(None).error == "no result"
    text = json.dumps({"status": 2, "message": "late", "tests": []})
    assert wpt.parse_outcome(text).error == "harness status 2: late"


def test_scores_and_results(tmp_path: Path):
    good = Outcome((("a", 0, ""), ("b", 0, "")))
    bad = Outcome((("a", 0, ""), ("b", 1, "why\nnot")))
    outcomes = {("x.any.js", "window"): bad, ("x.any.js", "worker"): good}
    old = {"w.any.js": {"window": 4}, "x.any.js": {"window": 2, "worker": 1}}
    assert wpt.drops(old, outcomes) == ["x.any.js (window): 1 tests pass, 2 before"]
    assert wpt.drops({}, outcomes) == []
    assert wpt.merge_scores(old, outcomes) == {
        "w.any.js": {"window": 4},
        "x.any.js": {"window": 1, "worker": 2},
    }
    file = tmp_path / "results.json"
    assert wpt.read_results(file) == {}
    file.write_text(json.dumps(wpt.results_json(outcomes)), "utf-8")
    assert wpt.read_results(file) == outcomes
    reference = {("x.any.js", "window"): good}
    lines = wpt.report(outcomes, reference, diff=True).splitlines()
    assert lines == [
        "x.any.js (window): 1/2, Chromium 2",
        "    - b: why not",
        "x.any.js (worker): 2/2",
    ]


def test_the_subset_file_names_sets_of_patterns():
    subset = wpt.read_subset(wpt.paths.repo_root() / "tools" / "wpt" / "subset.json")
    assert set(subset) == {"bodies", "crypto", "streams", "workers"}
    assert all(p.endswith(".any.js") for patterns in subset.values() for p in patterns)


@pytest.mark.parametrize("engine", ["chromium", "swb"])
def test_a_run(checkout: Path, engine: str):
    binary = None
    if engine == "swb":
        binary = swb.find_swb()
        if binary is None:
            pytest.skip("no swb binary")
    key = ("a/b/one.any.js", "window")
    outcome = wpt.run_all(checkout, [key], binary)[key]
    assert outcome.error == ""
    assert [(name, status) for name, status, _ in outcome.tests] == [
        ("the scripts ran", 0),
        ("the scope", 0),
        ("fails", 1),
    ]


def test_chromium_runs_the_worker_page(checkout: Path):
    # The stand-in of the harness passes the results of the worker on in one message. It takes the
    # callbacks away, so that the page does not report its own empty list when it has loaded.
    (checkout / "resources/testharness.js").write_text(
        HARNESS
        + """
function done() { postMessage(tests); }
function fetch_tests_from_worker(worker) {
  const report = callbacks.splice(0);
  worker.onmessage = (e) => report.forEach((f) => f(e.data, {status: 0, message: null}));
}
""",
        "utf-8",
    )
    key = ("a/b/one.any.js", "worker")
    outcome = wpt.run_all(checkout, [key], None)[key]
    assert outcome.names() == {"the scripts ran"}
    assert len(outcome.tests) == 3


@pytest.mark.parametrize(
    ("script", "error"),
    [
        ("echo garbage", "swb printed no result: garbage"),
        ("echo '[1]'", "swb printed no result: [1]"),
        ('echo \'{"error": "bad"}\'', "swb: bad"),
        ("echo '{\"value\": null}'", "no result"),
        ("echo oops >&2; exit 3", "swb exited with status 3: oops"),
        ("exec sleep 30", "swb did not end in 1 s"),
    ],
)
def test_a_failed_run_of_swb_is_an_error(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, script: str, error: str
):
    monkeypatch.setattr(wpt, "TIMEOUT_S", 1)
    binary = tmp_path / "swb"
    binary.write_text(f"#!/bin/sh\n{script}\n", "utf-8")
    binary.chmod(0o755)
    assert wpt.run_swb(binary, "http://127.0.0.1/") == Outcome(error=error)


def test_the_command(checkout: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch):
    root = tmp_path / "root"
    (root / "tools/wpt").mkdir(parents=True)
    (root / "tools/wpt/subset.json").write_text('{"all": ["a/b/*.any.js"]}', "utf-8")
    scores = root / "tools/wpt/scores.json"
    binary = root / "swb"
    binary.write_text("", "utf-8")
    monkeypatch.setattr(wpt.paths, "repo_root", lambda: root)
    passed = Outcome((("a", 0, ""),))
    monkeypatch.setattr(wpt, "run_all", lambda _d, keys, _b: dict.fromkeys(keys, passed))

    def command(*sets: str, scopes=wpt.SCOPES, update=False, directory=checkout) -> int:
        return wpt.wpt(sets, directory, False, scopes, update, False, binary)

    assert command(directory=root) == 2, "no checkout"
    assert command("nothing") == 2, "not a set"
    assert command("a/b/two.any.js", scopes=("window",)) == 2, "only for workers"
    scores.write_text('{"gone.any.js": {"window": 1}}', "utf-8")
    assert command("all", update=True) == 0
    assert "gone.any.js" in json.loads(scores.read_text("utf-8")), "a part keeps the rest"
    assert command(update=True) == 0
    assert json.loads(scores.read_text("utf-8")) == {
        "a/b/one.any.js": {"window": 1, "worker": 1},
        "a/b/two.any.js": {"worker": 1},
    }
    assert command() == 0
    scores.write_text('{"a/b/one.any.js": {"window": 2}}', "utf-8")
    assert command() == 1, "fewer tests pass"
