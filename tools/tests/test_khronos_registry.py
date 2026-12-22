"""The extract of the Khronos API registry for `swb-gl-ffi` (without network)."""

import pytest

from swbtools.khronos_registry import (
    EGL_COMMIT,
    GL_COMMIT,
    declared_names,
    extract,
    output_path,
    read_commands,
)

GL = """<registry><commands namespace="GL">
<command>
  <proto>void <name>glShaderSource</name></proto>
  <param class="shader"><ptype>GLuint</ptype> <name>shader</name></param>
  <param><ptype>GLsizei</ptype> <name>count</name></param>
  <param len="count">const <ptype>GLchar</ptype> *const*<name>string</name></param>
  <param len="count">const <ptype>GLint</ptype> *<name>length</name></param>
</command>
<command>
  <proto>const <ptype>GLubyte</ptype> *<name>glGetString</name></proto>
  <param group="StringName"><ptype>GLenum</ptype> <name>name</name></param>
</command>
<command>
  <proto><ptype>GLenum</ptype> <name>glGetError</name></proto>
</command>
</commands></registry>"""

EGL = """<registry><commands namespace="EGL">
<command>
  <proto><ptype>__eglMustCastToProperFunctionPointerType</ptype>
    <name>eglGetProcAddress</name></proto>
  <param>const char *<name>procname</name></param>
</command>
</commands></registry>"""


def test_declared_names_are_the_literals_of_the_loader() -> None:
    source = 'a: c"glGetError" => fn();\nb: c"eglGetProcAddress" => fn();\nc"glGetError"; c"other"'
    assert declared_names(source) == ["eglGetProcAddress", "glGetError"]


def test_types_are_tokens_without_the_name() -> None:
    commands = read_commands(GL)
    assert commands["glShaderSource"] == (
        "void",
        ["GLuint", "GLsizei", "const GLchar * const *", "const GLint *"],
    )
    assert commands["glGetString"] == ("const GLubyte *", ["GLenum"])
    assert commands["glGetError"] == ("GLenum", [])


def test_the_extract_has_the_notice_and_one_line_per_name() -> None:
    text = extract(["eglGetProcAddress", "glGetError"], {"egl.xml": EGL, "gl.xml": GL})
    assert "SPDX-License-Identifier: Apache-2.0" in text
    assert EGL_COMMIT in text and GL_COMMIT in text
    lines = [line for line in text.splitlines() if not line.startswith("#")]
    assert lines == [
        "eglGetProcAddress\t__eglMustCastToProperFunctionPointerType\tconst char *",
        "glGetError\tGLenum",
    ]
    with pytest.raises(KeyError):
        extract(["glMissing"], {"egl.xml": EGL, "gl.xml": GL})


def test_the_committed_extract_is_current() -> None:
    text = output_path().read_text(encoding="utf-8")
    assert EGL_COMMIT in text and GL_COMMIT in text
