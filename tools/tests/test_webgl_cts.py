"""The recorder of the Khronos GLSL ES 3.00 verdicts (M23 step 4a): the `#version` classification,
the merge without duplicates, the marks and the data file's format. No browser, no network."""

import copy
import json

from swbtools import webgl_cts as cts
from swbtools.webgl_cts import PageRecord

VS = "#version 300 es\nin vec4 p;\nvoid main() { gl_Position = p; }"
FS = "#version 300 es\nprecision mediump float;\nout vec4 c;\nvoid main() { c = vec4(1); }"
BAD = "#version 300 es\nvoid main() { x = 1; }"
OLD = "void main() { gl_Position = vec4(0); }"
ERR = "ERROR: 0:2: 'x' : undeclared identifier\n"


def compile_(stage, source, status=True, log=""):
    return {"stage": stage, "source": source, "status": status, "log": log}


def link(shaders, bindings=None, status=True, log="", reflection=None):
    entry = {"shaders": shaders, "bindings": bindings or {}, "status": status, "log": log}
    if reflection is not None:
        entry["reflection"] = reflection
    return entry


def sample():
    """Two pages in two renderers. `a.html` makes a good program; `b.html` makes the same
    program again, a failing compile and an ES 1.00 shader; on llvmpipe the failing compile
    has another log text with the same first error, and `c.html` is only in swiftshader."""
    reflection = {"attribs": [], "uniforms": []}
    page_a = PageRecord(
        compiles=[compile_("vertex", VS), compile_("fragment", FS)],
        links=[link([0, 1], {"p": 0}, reflection=reflection)],
        finished=True,
    )
    page_b = PageRecord(
        compiles=[
            compile_("vertex", VS),
            compile_("fragment", FS),
            compile_("fragment", BAD, False, ERR),
            compile_("vertex", OLD),
        ],
        links=[link([0, 1], {"p": 0}, reflection=reflection), link([3, 2], status=False, log="x")],
        finished=True,
    )
    swift = {"a.html": copy.deepcopy(page_a), "b.html": page_b}
    llvm_b = PageRecord(
        compiles=[
            compile_("vertex", VS),
            compile_("fragment", FS),
            compile_("fragment", BAD, False, ERR + "extra line\n"),
            compile_("vertex", OLD),
        ],
        links=copy.deepcopy(page_b.links),
        finished=True,
    )
    llvm = {"a.html": page_a, "b.html": llvm_b}
    swift["c.html"] = PageRecord(compiles=[compile_("fragment", "precision highp int;")])
    return {"swiftshader": swift, "llvmpipe": llvm}


def test_language_by_the_version_rule():
    assert cts.language(VS) == "300 es"
    assert cts.language("  /* c */ #version 300 es // x\nvoid main() {}") == "300 es"
    assert cts.language("#version   300   es\n") == "300 es"
    assert cts.language("#version 310 es\n") == "310 es"
    assert cts.language(OLD) == "100"
    assert cts.language("") == "100"
    # A directive that is not first: no language directive (ADR 0061 section 2).
    late = "precision mediump float;\n#version 300 es\n"
    assert cts.language(late) == "100"
    assert cts.misplaced_version(late)
    assert not cts.misplaced_version(VS)
    assert not cts.misplaced_version(OLD)


def test_first_error_line():
    assert cts.first_error("") == ""
    assert cts.first_error("WARNING: 0:1: x\nERROR: 0:3: a\nERROR: 0:4: b\n") == "ERROR: 0:3: a"


def test_page_list(tmp_path):
    directory = tmp_path / cts.TEST_DIR
    directory.mkdir(parents=True)
    (directory / cts.LIST_FILE).write_text("a.html\n--min-version 2.0.1 b.html\n\n# c\n")
    assert cts.page_names(tmp_path) == ["a.html", "b.html"]


def test_merge_has_no_duplicates():
    data = cts.merge(sample())
    sources = [(c["stage"], c["source"]) for c in data["compiles"]]
    assert len(sources) == len(set(sources)) == 5
    assert [c["id"] for c in data["compiles"]] == [0, 1, 2, 3, 4]
    vs = data["compiles"][0]
    assert vs["pages"] == ["a.html", "b.html"]
    assert vs["language"] == "300 es"
    old = next(c for c in data["compiles"] if c["source"] == OLD)
    assert old["language"] == "100"
    # The link of page a and page b is one case; the failing link is the other.
    assert len(data["links"]) == 2
    good = data["links"][0]
    assert good["shaders"] == [0, 1]
    assert good["bindings"] == {"p": 0}
    assert good["pages"] == ["a.html", "b.html"]
    assert good["swiftshader"]["reflection"] == {"attribs": [], "uniforms": []}
    # The shaders of a link are ordered by stage (vertex first), then by index.
    assert data["links"][1]["shaders"] == [3, 2]
    assert data["links"][1]["llvmpipe"]["status"] is False


def test_marks():
    data = cts.merge(sample())
    bad = next(c for c in data["compiles"] if c["source"] == BAD)
    # The logs differ, the status and the first error line do not.
    assert bad["differs"] == []
    assert bad["swiftshader"]["log"] != bad["llvmpipe"]["log"]
    only = next(c for c in data["compiles"] if c["source"] == "precision highp int;")
    assert only["missing_in"] == ["llvmpipe"]
    assert only["llvmpipe"] is None
    assert "missing_in" not in bad


def test_marks_of_a_different_verdict():
    records = sample()
    records["llvmpipe"]["b.html"].compiles[2] = compile_(
        "fragment", BAD, False, "ERROR: 0:9: other\n"
    )
    data = cts.merge(records)
    bad = next(c for c in data["compiles"] if c["source"] == BAD)
    assert bad["differs"] == ["first_error"]
    records["llvmpipe"]["b.html"].compiles[2] = compile_("fragment", BAD, True, "")
    bad = next(c for c in cts.merge(records)["compiles"] if c["source"] == BAD)
    assert bad["differs"] == ["status", "first_error"]


def test_a_changing_verdict_is_unstable():
    records = sample()
    records["swiftshader"]["b.html"].compiles[2] = compile_("fragment", BAD, True, "")
    data = cts.merge(records)
    bad = next(c for c in data["compiles"] if c["source"] == BAD)
    assert "unstable" not in bad  # one making only
    records["swiftshader"]["a.html"].compiles.append(compile_("fragment", BAD, False, ERR))
    bad = next(c for c in cts.merge(records)["compiles"] if c["source"] == BAD)
    assert bad["unstable"] == ["swiftshader"]


def test_reflection_marks():
    records = sample()
    other = {"attribs": [], "uniforms": [{"name": "u"}]}
    records["llvmpipe"]["a.html"] = PageRecord(
        compiles=records["llvmpipe"]["a.html"].compiles,
        links=[link([0, 1], {"p": 0}, reflection=other)],
        finished=True,
    )
    data = cts.merge(records)
    assert data["links"][0]["reflection_differs"] is True
    assert "reflection_differs" not in data["links"][1]


def test_counts():
    summary = cts.counts(cts.merge(sample()))
    assert summary["compiles"] == 5
    assert summary["compiles_es300"] == 3
    assert summary["compiles_es100"] == 2
    assert summary["compiles_other"] == 0
    assert summary["links"] == 2
    assert summary["compiles_differ"] == 0
    assert summary["compiles_one_renderer"] == 1
    assert summary["compile_failures_swiftshader"] == 1
    assert summary["compile_failures_es300_llvmpipe"] == 1
    assert summary["link_failures_swiftshader"] == 1


def test_data_file_format():
    merged = cts.merge(sample())
    header = {"suite": {"commit": "abc"}, "counts": cts.counts(merged)}
    text = cts.data_text(header, merged)
    data = json.loads(text)
    assert data["suite"]["commit"] == "abc"
    assert data["compiles"] == merged["compiles"]
    assert data["links"] == merged["links"]
    # Compact, one case per line: the header line, 2 section markers and the cases.
    lines = text.splitlines()
    assert lines[1] == '"compiles":['
    assert len(lines) == 1 + 1 + 5 + 1 + 1 + 2 + 1
    cases = [json.loads(line.removesuffix(",")) for line in lines[2:7]]
    assert [c["id"] for c in cases] == [0, 1, 2, 3, 4]
    assert text.endswith("]}\n")


def test_a_page_that_does_not_answer_is_reported():
    import asyncio

    class Hung:
        async def evaluate(self, expression):
            await asyncio.Event().wait()

    class Answers:
        def __init__(self, cases):
            self.cases = cases

        async def evaluate(self, expression):
            return self.cases if "__cts" in expression else [3, 0]

    async def run(page):
        record = PageRecord()
        return await cts.read_page(page, record), record

    cts.READ_TIMEOUT_S, saved = 0.05, cts.READ_TIMEOUT_S
    try:
        answered, record = asyncio.run(run(Hung()))
        assert not answered
        assert "hung" in record.error
        good = json.dumps({"compiles": [compile_("vertex", VS)], "links": []})
        answered, record = asyncio.run(run(Answers(good)))
        assert answered and record.results == [3, 0] and record.error == ""
        assert len(record.compiles) == 1
    finally:
        cts.READ_TIMEOUT_S = saved


def test_a_link_verdict_compares_status_and_log():
    records = sample()
    records["llvmpipe"]["b.html"].links = [
        link([0, 1], {"p": 0}, reflection={"attribs": [], "uniforms": []}),
        link([3, 2], status=False, log="y"),
    ]
    data = cts.merge(records)
    assert data["links"][1]["differs"] == ["log"]
    assert data["links"][0]["differs"] == []


def test_a_changing_reflection_is_unstable():
    records = sample()
    records["swiftshader"]["b.html"].links[0] = link(
        [0, 1], {"p": 0}, reflection={"attribs": [], "uniforms": [{"name": "u"}]}
    )
    assert cts.merge(records)["links"][0]["unstable"] == ["swiftshader"]
