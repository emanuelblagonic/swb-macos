//! The shader source for the OpenGL 4.1 of macOS (ADR 0179).
//!
//! The browser's shader checker writes GLSL 4.10 for this driver (the
//! dialect of `swb-glsl`), and that text goes to the driver as it is. Text
//! in GLSL ES 3.00 gets the version line of GLSL 4.10: GLSL 4.10 takes
//! the precision statements and qualifiers of GLSL ES, so a shader that
//! needs nothing else of the dialect compiles (the shaders that tests
//! write by hand). Any other difference stays, and the driver refuses the
//! shader.

use std::borrow::Cow;

/// The version line of GLSL ES 3.00 and of GLSL 4.10 core.
const ES_VERSION: &[u8] = b"#version 300 es\n";
const CORE_VERSION: &[u8] = b"#version 410 core\n";

/// `source` for the driver: with the version line of GLSL 4.10 in place of
/// the version line of GLSL ES 3.00.
pub(super) fn for_driver(source: &[u8]) -> Cow<'_, [u8]> {
    match source.strip_prefix(ES_VERSION) {
        Some(rest) => Cow::Owned([CORE_VERSION, rest].concat()),
        None => Cow::Borrowed(source),
    }
}

#[cfg(test)]
mod tests {
    use super::for_driver;

    #[test]
    fn only_the_version_line_of_glsl_es_changes() {
        assert_eq!(
            for_driver(b"#version 300 es\nprecision mediump float;\n").as_ref(),
            b"#version 410 core\nprecision mediump float;\n"
        );
        for same in [
            &b"#version 410 core\nvoid main() {}\n"[..],
            b"#version 300 es",
            b" #version 300 es\n",
            b"#version 100\n",
            b"",
        ] {
            assert_eq!(for_driver(same).as_ref(), same);
        }
    }
}
