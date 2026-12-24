//! The check of the vertex arrays of a draw against the sizes of their
//! buffers (WebGL 1 §6.6 "Enabled Vertex Attributes and Range Checking",
//! ADR 0180 section 6).
//!
//! WebGL allows two answers for a draw that reads an array past the end of
//! its buffer: `INVALID_OPERATION` without a draw, or a draw that reads
//! values of the buffer or zero. With robust buffer access (Linux, ADR
//! 0060 section 7) swb draws, as Chromium does there. On macOS the driver
//! has no robust buffer access and the GPU process refuses the draw (ADR
//! 0179 section 5); its error arrives after the call. This check gives the
//! error at the call, as Chromium on macOS does (measured: probe case
//! `webgl1-draws`), with the rule of the GPU process: an enabled array
//! that the program reads must hold the last vertex of the draw (or, with a
//! divisor, the last instance). It is the answer for the page only: the
//! GPU process does not trust it and checks every draw itself.

use swb_glsl::Program;

use super::context::Context;

/// True where the check runs: the platform whose GPU process refuses the
/// draw.
const CHECKED: bool = cfg!(target_os = "macos");

/// What a draw reads of the arrays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Reads {
    /// The largest vertex index; `None` when the draw reads no vertex
    /// (restart indices only).
    pub(super) last_vertex: Option<u64>,
    /// The number of instances (1 for a draw without instances).
    pub(super) instances: u64,
}

impl Context {
    /// True if an enabled array that the program `link` reads is too small
    /// for a draw with `reads`. False without the check (see the module
    /// docs) and for a draw without a vertex.
    pub(super) fn arrays_are_too_small(&self, link: &Program, reads: Reads) -> bool {
        if !CHECKED {
            return false;
        }
        self.small_array(link, reads)
    }

    /// The check of [`Context::arrays_are_too_small`] on every platform.
    fn small_array(&self, link: &Program, reads: Reads) -> bool {
        let Some(last_vertex) = reads.last_vertex else {
            return false;
        };
        let attribs = &self.shadow.vertex.current().attribs;
        let too_small = |location: u32| {
            let Some(a) = attribs.get(location as usize).filter(|a| a.enabled) else {
                return false;
            };
            let last = match a.divisor {
                0 => last_vertex,
                divisor => reads.instances.saturating_sub(1) / u64::from(divisor),
            };
            let size = a
                .buffer
                .and_then(|id| self.shadow.buffers.get(&id))
                .map_or(0, |b| b.size);
            a.end_of(last).is_none_or(|end| end > size)
        };
        link.attributes.iter().any(|input| {
            let Some(first) = input.location else {
                return false;
            };
            (first..first.saturating_add(super::vertex::locations(input.ty))).any(too_small)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::super::tests::{context, own};
    use super::super::tests_objects::program;
    use super::Reads;
    use crate::webgl::context::{BufferInput, Context};

    const ARRAY_BUFFER: u32 = 0x8892;
    const FLOAT: u32 = 0x1406;

    /// A context with a program that reads `p` (a `vec4` at 0) and `q` (a
    /// `float` at 1) and one buffer of 48 floats for both arrays.
    fn arrays() -> (Context, Rc<swb_glsl::Program>) {
        let (mut gl, _) = context();
        let p = program(
            &mut gl,
            "#version 300 es\nlayout(location = 0) in vec4 p; layout(location = 1) in float q;\n\
             void main() { gl_Position = p + q; }",
            "#version 300 es\nprecision mediump float; out vec4 c; void main() { c = vec4(1); }",
        );
        let link = gl.shadow.programs.programs[&p]
            .linked_program()
            .cloned()
            .unwrap();
        let buffer = gl.create_buffer().unwrap();
        gl.bind_buffer(ARRAY_BUFFER, own(&gl, buffer));
        gl.buffer_data(ARRAY_BUFFER, BufferInput::Size(192), 0x88E4);
        for (index, size) in [(0, 4), (1, 1)] {
            gl.set_attrib_array(index, true);
            gl.vertex_attrib_pointer(index, size, FLOAT, false, 0, 0, false);
        }
        (gl, link)
    }

    fn reads(last_vertex: Option<u64>, instances: u64) -> Reads {
        Reads {
            last_vertex,
            instances,
        }
    }

    #[test]
    fn an_array_must_hold_the_last_vertex() {
        let (gl, link) = arrays();
        // 48 floats: 12 elements of `p`.
        assert!(!gl.small_array(&link, reads(Some(11), 1)));
        assert!(gl.small_array(&link, reads(Some(12), 1)));
        assert!(gl.small_array(&link, reads(Some(u64::MAX), 1)));
        // A draw without a vertex reads nothing.
        assert!(!gl.small_array(&link, reads(None, 1)));
    }

    #[test]
    fn an_array_with_a_divisor_must_hold_the_last_instance() {
        let (mut gl, link) = arrays();
        gl.vertex_attrib_divisor(1, 2);
        // 48 elements of `q`, one for two instances.
        assert!(!gl.small_array(&link, reads(Some(0), 96)));
        assert!(gl.small_array(&link, reads(Some(0), 97)));
    }

    #[test]
    fn arrays_that_the_program_does_not_read_do_not_count() {
        let (mut gl, link) = arrays();
        gl.set_attrib_array(5, true);
        gl.vertex_attrib_pointer(5, 4, FLOAT, false, 0, 184, false);
        assert!(!gl.small_array(&link, reads(Some(2), 1)));
        // An array that is off gives the constant value.
        gl.set_attrib_array(0, false);
        assert!(!gl.small_array(&link, reads(Some(40), 1)));
        assert!(gl.small_array(&link, reads(Some(48), 1)));
    }
}
