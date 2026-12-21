"""`swbtools webgl-design-data` (M23 step 4b): the data file from probe answers. No browser."""

import json

import pytest

from swbtools import webgl_design as wd

FS = "#version 300 es\nprecision mediump float;\nout vec4 c;\nvoid main() { c = vec4(1); }"
VS = "#version 300 es\nvoid main() { gl_Position = vec4(0); }"


def probe_case(name, js):
    return {"name": name, "measure": [{"js": js}]}


PROGRAMS = {
    "linked": {
        "vs": VS,
        "fs": FS,
        "bind": [[2, "a"]],
        "uniforms": ["u"],
        "attribs": ["a"],
        "outputs": [],
    },
    "failed": {"vs": VS, "fs": FS, "bind": [], "uniforms": [], "attribs": [], "outputs": []},
}


def probe():
    shaders = json.dumps({"good": FS, "vert": VS})
    link_js = (
        f"const pairs = {json.dumps({'ok': [VS, FS]})};\n"
        f"const bound = __link(gl, {json.dumps(VS)}, {json.dumps(FS)}, x);"
    )
    cases = [
        probe_case(
            "compile", f"const shaders = {shaders};\nconst vertex = {json.dumps(['vert'])};"
        ),
        probe_case("version-position", f"const shaders = {json.dumps({'v': FS})};"),
        probe_case("macro-underscores", f"const shaders = {json.dumps({'m': FS})};"),
        probe_case("front-end", f"const shaders = {json.dumps({'f': FS})};"),
        probe_case("semantics", f"const shaders = {json.dumps({'s': FS})};"),
        probe_case("link", link_js),
        probe_case("reflection", f"const r = __link(gl, {json.dumps(VS)}, {json.dumps(FS)});"),
        probe_case("link-rules", f"const programs = {json.dumps(PROGRAMS)};"),
    ]
    return {"cases": cases}


def verdicts(good_log=""):
    compile_ = {
        "good": {"status": True, "log": good_log},
        "vert": {"status": True, "log": ""},
    }
    single = {"status": True, "log": ""}
    link = {
        k: {f: (True if f in ("vs", "fs", "link") else "") for f in wd.LINK_FIELDS}
        for k in ("ok", "bind-alias")
    }
    reflection = {f: (True if f in ("vs", "fs", "link") else "") for f in wd.REFLECTION_FIELDS}
    reflection.update({"reflect": {}, "locations": {}, "attribs": []})
    linked = {f: (True if f in ("vs", "fs", "link") else "") for f in wd.LINK_FIELDS}
    linked.update({"reflect": {}, "locations": {"u": True}, "attribs": {"a": 2}, "fragData": {}})
    failed = {f: (f in ("vs", "fs")) if f in ("vs", "fs", "link") else "" for f in wd.LINK_FIELDS}
    return {
        "compile": compile_,
        "version-position": {"v": single},
        "macro-underscores": {"m": single},
        "front-end": {"f": single},
        "semantics": {"s": single},
        "link": link,
        "reflection": reflection,
        "link-rules": {"linked": linked, "failed": failed},
    }


def answer_file(path, values):
    cases = [{"name": n, "results": [{"value": v}]} for n, v in values.items()]
    path.write_text(json.dumps({"cases": cases}))
    return path


def test_equal_answers_give_one_chromium_verdict(tmp_path):
    probe_file = tmp_path / "probe.json"
    probe_file.write_text(json.dumps(probe()))
    v = verdicts()
    files = [answer_file(tmp_path / "a.json", v), answer_file(tmp_path / "b.json", v)]
    data = wd.build(probe_file, files)
    by_name = {c["name"]: c for c in data["compile"]}
    assert by_name["vert"]["stage"] == "vertex"
    assert by_name["good"]["stage"] == "fragment"
    assert by_name["good"]["chromium"] == {"status": True, "log": ""}
    assert [c["name"] for c in data["link"]] == ["ok", "bind-alias"]
    assert data["link"][1]["bind"] == [[3, "a"], [3, "b"]]
    assert data["reflection"]["vertex"] == VS
    assert "chromium" in data["reflection"]
    rules = {c["name"]: c for c in data["link_rules"]}
    assert rules["linked"]["bind"] == [[2, "a"]]
    assert rules["linked"]["uniforms"] == ["u"]
    assert rules["linked"]["chromium"]["attribs"] == {"a": 2}
    # A program that did not link has no reflection.
    assert rules["failed"]["chromium"]["link"] is False
    assert "reflect" not in rules["failed"]["chromium"]


def test_different_answers_keep_both_renderers(tmp_path):
    probe_file = tmp_path / "probe.json"
    probe_file.write_text(json.dumps(probe()))
    files = [
        answer_file(tmp_path / "a.json", verdicts()),
        answer_file(tmp_path / "b.json", verdicts("WARNING: 0:1: x\n")),
    ]
    good = next(c for c in wd.build(probe_file, files)["compile"] if c["name"] == "good")
    assert "chromium" not in good
    assert good["llvmpipe"]["log"] == "WARNING: 0:1: x\n"
    assert good["swiftshader"]["log"] == ""


def test_write_is_stable_and_pairs_are_required(tmp_path):
    probe_file = tmp_path / "probe.json"
    probe_file.write_text(json.dumps(probe()))
    v = verdicts()
    a = answer_file(tmp_path / "a.json", v)
    b = answer_file(tmp_path / "b.json", v)
    out = tmp_path / "out.json"
    assert wd.write([a, b], out, probe_file) == 0
    first = out.read_bytes()
    assert wd.write([a, b], out, probe_file) == 0
    assert out.read_bytes() == first
    assert first.endswith(b"\n")
    assert wd.write([a], out, probe_file) == 1
    with pytest.raises(wd.DesignDataError):
        wd.build(probe_file, [a])
