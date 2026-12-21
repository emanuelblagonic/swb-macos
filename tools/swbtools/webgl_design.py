"""`swbtools webgl-design-data`: writes `crates/glsl/tests/data/chromium-webgl-design.json`
(M23 steps 3, 4b, 4c and 4d) from the answer files of `tools/probes/webgl-design.json`. No browser.

The answer files are the output of `swbtools probe --json --webgl RENDERER ...`, given in pairs
(SwiftShader, llvmpipe); a later pair overrides the cases of an earlier one. The shaders come
from the probe file's JavaScript (the constants `shaders`, `vertex`, `pairs` and `programs`, the
calls of `__link`); the verdicts come from the answers. Where both renderers agree the entry has one
`chromium` answer, else one answer for each renderer.
"""

import json
import re
from collections.abc import Sequence
from pathlib import Path
from typing import Any

from swbtools import paths

PROBE_FILE = "tools/probes/webgl-design.json"
DATA_FILE = "crates/glsl/tests/data/chromium-webgl-design.json"
RENDERERS = ("swiftshader", "llvmpipe")
COMPILE_CASES = ("compile", "version-position", "macro-underscores", "front-end", "semantics")
LINK_FIELDS = ["vs", "fs", "vlog", "flog", "link", "log"]
REFLECTION_FIELDS = ("vs", "fs", "link", "log", "reflect", "locations", "attribs")
# The case `link-rules` (step 4d): the answers of a linked program also have its reflection.
LINK_RULE_FIELDS = (*LINK_FIELDS, "reflect", "locations", "attribs", "fragData")
LINK_RULE_INPUTS = ("bind", "uniforms", "attribs", "outputs")
STRING = r'"(?:[^"\\]|\\.)*"'

ABOUT = (
    "Chromium 148's answers to the shader cases of tools/probes/webgl-design.json "
    "(compile, link, reflection, version-position, macro-underscores, front-end, semantics, "
    "link-rules), headless, --webgl swiftshader and --webgl llvmpipe (M23 steps 3, 4b, 4c and 4d). "
    "'chromium' holds the answer when both renderers agree."
)


class DesignDataError(Exception):
    """The probe file or an answer file does not have the expected shape."""


def _load_answers(files: list[Path]) -> dict[str, dict]:
    if len(files) % 2 != 0 or not files:
        raise DesignDataError("give the answer files in pairs: SWIFTSHADER.json LLVMPIPE.json")
    answers: dict[str, dict] = {"swiftshader": {}, "llvmpipe": {}}
    for i, path in enumerate(files):
        for case in json.loads(path.read_text())["cases"]:
            answers[RENDERERS[i % 2]][case["name"]] = case["results"][0]["value"]
    return answers


def _js_object(js: str, name: str) -> Any:
    marker = f"const {name} = "
    start = js.index(marker) + len(marker)
    value, _ = json.JSONDecoder().raw_decode(js, start)
    return value


def _verdict(answers: dict, case: str, key: str | None, fields: Sequence[str]) -> dict:
    """The answer of both renderers, or of each. A field that an answer lacks is left out (the
    reflection of a program that did not link)."""
    per = {}
    for renderer in RENDERERS:
        value = answers[renderer][case]
        if key is not None:
            value = value[key]
        per[renderer] = {f: value[f] for f in fields if f in value}
    if per["swiftshader"] == per["llvmpipe"]:
        return {"chromium": per["swiftshader"]}
    return dict(per)


def _compile_cases(probe: dict, answers: dict) -> list[dict]:
    out = []
    for case in COMPILE_CASES:
        js = probe[case]["measure"][0]["js"]
        vertex = _js_object(js, "vertex") if "const vertex" in js else []
        for name, source in _js_object(js, "shaders").items():
            entry = {
                "case": case,
                "name": name,
                "stage": "vertex" if name in vertex else "fragment",
                "source": source,
            }
            entry.update(_verdict(answers, case, name, ["status", "log"]))
            out.append(entry)
    return out


def _link_cases(probe: dict, answers: dict) -> list[dict]:
    js = probe["link"]["measure"][0]["js"]
    out = []
    for name, (vs, fs) in _js_object(js, "pairs").items():
        entry = {"name": name, "vertex": vs, "fragment": fs, "bind": []}
        entry.update(_verdict(answers, "link", name, LINK_FIELDS))
        out.append(entry)
    m = re.search(rf"const bound = __link\(gl, ({STRING}), ({STRING}),", js)
    if m is None:
        raise DesignDataError("the link case has no `bound` call")
    entry = {
        "name": "bind-alias",
        "vertex": json.loads(m.group(1)),
        "fragment": json.loads(m.group(2)),
        "bind": [[3, "a"], [3, "b"]],
    }
    entry.update(_verdict(answers, "link", "bind-alias", LINK_FIELDS))
    out.append(entry)
    return out


def _reflection(probe: dict, answers: dict) -> dict:
    js = probe["reflection"]["measure"][0]["js"]
    m = re.search(rf"__link\(gl, ({STRING}), ({STRING})\)", js)
    if m is None:
        raise DesignDataError("the reflection case has no `__link` call")
    out = {"vertex": json.loads(m.group(1)), "fragment": json.loads(m.group(2))}
    out.update(_verdict(answers, "reflection", None, REFLECTION_FIELDS))
    return out


def _link_rule_cases(probe: dict, answers: dict) -> list[dict]:
    js = probe["link-rules"]["measure"][0]["js"]
    out = []
    for name, p in _js_object(js, "programs").items():
        entry = {"name": name, "vertex": p["vs"], "fragment": p["fs"]}
        entry.update({k: p[k] for k in LINK_RULE_INPUTS})
        entry.update(_verdict(answers, "link-rules", name, LINK_RULE_FIELDS))
        out.append(entry)
    return out


def build(probe_file: Path, answer_files: list[Path]) -> dict:
    """The data of the file, from the probe file and the answer files."""
    probe = {c["name"]: c for c in json.loads(probe_file.read_text())["cases"]}
    answers = _load_answers(answer_files)
    try:
        return {
            "about": ABOUT,
            "compile": _compile_cases(probe, answers),
            "link": _link_cases(probe, answers),
            "reflection": _reflection(probe, answers),
            "link_rules": _link_rule_cases(probe, answers),
        }
    except (KeyError, ValueError) as e:
        raise DesignDataError(f"missing case or constant: {e}") from e


def write(answer_files: list[Path], out: Path | None, probe_file: Path | None) -> int:
    """Writes the data file; returns the exit code."""
    root = paths.repo_root()
    try:
        data = build(probe_file or root / PROBE_FILE, answer_files)
    except DesignDataError as e:
        print(f"webgl-design-data: {e}")
        return 1
    target = out or root / DATA_FILE
    target.write_text(json.dumps(data, indent=1) + "\n")
    print(
        f"{target}: {len(data['compile'])} compile cases, {len(data['link'])} link cases, "
        f"{len(data['link_rules'])} link rule cases"
    )
    return 0
