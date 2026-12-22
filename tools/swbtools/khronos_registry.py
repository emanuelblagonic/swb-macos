"""`swbtools khronos-registry`: the registry extract of `swb-gl-ffi`.

Writes `crates/gl-ffi/tests/data/khronos-commands.txt`: for each EGL and
OpenGL ES function that `crates/gl-ffi/src/loader.rs` declares (the names
of its `c"egl..."` and `c"gl..."` literals), the return type and the
parameter types of the Khronos API registry (`egl.xml` of
https://github.com/KhronosGroup/EGL-Registry, `gl.xml` of
https://github.com/KhronosGroup/OpenGL-Registry; Apache-2.0) at the pinned
commits below. The test `declarations` of `swb-gl-ffi` compares each
declaration with it (ADR 0060 section 8).

The files are downloaded once into `out/khronos/COMMIT/`. A type is
written as its tokens (words and `*`) separated by single spaces, for
example `const GLchar * const *`.
"""

import logging
import re
import urllib.request
import xml.etree.ElementTree as ET
from pathlib import Path

from swbtools import paths

log = logging.getLogger(__name__)

EGL_COMMIT = "aa39a34729e6d20b0b982e279c351976a5c91075"
"""The commit of EGL-Registry (its HEAD on 2026-12-21)."""

GL_COMMIT = "6af574a14089ccfee87efe230ebcdd8742859813"
"""The commit of OpenGL-Registry (its HEAD on 2026-12-21)."""

SOURCES = {
    "egl.xml": (
        "https://github.com/KhronosGroup/EGL-Registry",
        EGL_COMMIT,
        f"https://raw.githubusercontent.com/KhronosGroup/EGL-Registry/{EGL_COMMIT}/api/egl.xml",
    ),
    "gl.xml": (
        "https://github.com/KhronosGroup/OpenGL-Registry",
        GL_COMMIT,
        f"https://raw.githubusercontent.com/KhronosGroup/OpenGL-Registry/{GL_COMMIT}/xml/gl.xml",
    ),
}

NOTICE = """\
# Extract of the Khronos API registry: the return type and the parameter
# types of each EGL and OpenGL ES function that crates/gl-ffi/src/loader.rs
# declares. Test data of swb-gl-ffi (the test `declarations`); written by
# `uv run --project tools swbtools khronos-registry`. Do not edit.
#
# Sources:
{sources}
#
# Copyright 2013-2026 The Khronos Group Inc.
# SPDX-License-Identifier: Apache-2.0
#
# Format: one function a line, tab-separated: the name, the return type,
# then the type of each parameter; a type is its C tokens separated by
# single spaces.
"""

DECLARED = re.compile(r'c"((?:egl|gl)[A-Za-z0-9]+)"')


def output_path() -> Path:
    """Returns `crates/gl-ffi/tests/data/khronos-commands.txt`."""
    return paths.repo_root() / "crates" / "gl-ffi" / "tests" / "data" / "khronos-commands.txt"


def declared_names(source: str) -> list[str]:
    """The function names of the `c"..."` literals of `loader.rs`, sorted,
    without duplicates."""
    return sorted(set(DECLARED.findall(source)))


def registry_file(name: str) -> Path:
    """The local copy of `egl.xml` or `gl.xml`; downloads it if missing."""
    _, commit, url = SOURCES[name]
    path = paths.out_dir() / "khronos" / commit / name
    if not path.is_file():
        log.info("downloading %s", url)
        path.parent.mkdir(parents=True, exist_ok=True)
        with urllib.request.urlopen(url, timeout=300) as response:
            path.write_bytes(response.read())
    return path


def type_tokens(element: ET.Element) -> str:
    """The C type of a `<proto>` or `<param>`: its text without the
    `<name>` element, as tokens separated by single spaces."""
    parts = [element.text or ""]
    for child in element:
        if child.tag != "name":
            parts.append(child.text or "")
        parts.append(child.tail or "")
    return " ".join(re.findall(r"\w+|\*", "".join(parts)))


def read_commands(xml: str) -> dict[str, tuple[str, list[str]]]:
    """Each command of a registry file: its return type and parameter
    types."""
    root = ET.fromstring(xml)
    commands: dict[str, tuple[str, list[str]]] = {}
    for command in root.iter("command"):
        proto = command.find("proto")
        if proto is None:
            continue
        name = proto.findtext("name")
        if not name:
            continue
        parameters = [type_tokens(param) for param in command.findall("param")]
        commands[name] = (type_tokens(proto), parameters)
    return commands


def extract(names: list[str], registries: dict[str, str]) -> str:
    """The text of the extract for `names`, from the registry files
    (`egl.xml` for `egl*`, `gl.xml` for `gl*`). Raises `KeyError` for a
    name that the registry does not have."""
    commands = {file: read_commands(text) for file, text in registries.items()}
    sources = "\n".join(
        f"#   {file}: {repository} at commit {commit}"
        for file, (repository, commit, _) in SOURCES.items()
    )
    lines = [NOTICE.format(sources=sources)]
    for name in names:
        file = "egl.xml" if name.startswith("egl") else "gl.xml"
        if name not in commands[file]:
            raise KeyError(f"{name} is not a command of {file}")
        result, parameters = commands[file][name]
        lines.append("\t".join([name, result, *parameters]) + "\n")
    return "".join(lines)


def write_khronos_registry() -> int:
    """Writes the extract; 0 on success."""
    loader = paths.repo_root() / "crates" / "gl-ffi" / "src" / "loader.rs"
    names = declared_names(loader.read_text(encoding="utf-8"))
    registries = {file: registry_file(file).read_text(encoding="utf-8") for file in SOURCES}
    text = extract(names, registries)
    path = output_path()
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")
    log.info("wrote %s (%d functions)", path, len(names))
    return 0
