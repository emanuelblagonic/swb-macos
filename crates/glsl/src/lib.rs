//! The GLSL ES 3.00 shader checker of WebGL 2 (ADR 0061).
//!
//! Every shader of a page goes through [`compile`] before the driver sees
//! it. The front end (M23 step 4b): characters and lines, the `#version`
//! rule, the preprocessor, tokens, the parser into an arena tree, the
//! limits against hostile shaders, and the info log in Chromium's form. The
//! semantic checks (step 4c, `sema/`): types, scopes, qualifiers,
//! precision, constant folding, statements, the built-in variables and
//! functions; their results are in [`types::Info`]. The link (step 4d,
//! [`link`]): interface matching, attribute locations, the counting of
//! GLSL ES 3.00 chapter 11 that Chromium does at link, and the reflection;
//! it writes the emitted text of both shaders (`emit`): new GLSL ES 3.00
//! from the checked tree, with renamed names and the defensive transforms
//! (ADR 0061 sections 4 and 5), or GLSL 4.10 for the OpenGL of macOS
//! ([`Dialect`], ADR 0179).
//!
//! Specifications: GLSL ES 3.00 revision 6
//! (<https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>),
//! WebGL 1.0 (<https://registry.khronos.org/webgl/specs/latest/1.0/>) and
//! 2.0 (<https://registry.khronos.org/webgl/specs/latest/2.0/>).
//!
//! No `unsafe`, no dependencies, no logging: warnings are part of the
//! result and the caller logs.

mod chars;
mod diag;
mod emit;
mod limits;
mod link;
mod names;
mod parser;
mod pp;
mod sema;
mod token;
pub mod tree;
pub mod types;

pub use diag::{Diagnostic, Location, Severity};
pub use emit::{Dialect, Emitted, InterfaceKind, InterfaceVariable};
pub use limits::Limits;
pub use link::{ActiveAttribute, ActiveOutput, ActiveUniform, Bindings, Program, link};
pub use names::{NameId, Names};

/// The shader stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// A vertex shader.
    Vertex,
    /// A fragment shader.
    Fragment,
}

/// A construct that swb does not support yet and that made the compile
/// fail. The caller logs a warning for it (ADR 0061 section 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsupported {
    /// A GLSL ES 1.00 shader (no `#version 300 es`).
    Essl100,
    /// A uniform block.
    UniformBlocks,
}

/// The result of a compile.
#[derive(Clone, Debug)]
pub struct Shader {
    /// The stage that was compiled.
    pub stage: Stage,
    /// `COMPILE_STATUS`.
    pub compiled: bool,
    /// The info log (ADR 0061 section 6): "" without diagnostics, else one
    /// line per diagnostic and a NUL at the end.
    pub log: String,
    /// The diagnostics of the log: the warnings before the first error in
    /// source order, then that error.
    pub diagnostics: Vec<Diagnostic>,
    /// The parsed shader, when it compiled.
    pub tree: Option<tree::Tree>,
    /// The results of the semantic checks, when it compiled.
    pub info: Option<types::Info>,
    /// What swb does not support, if that made the compile fail.
    pub unsupported: Option<Unsupported>,
}

/// Checks one shader source of a WebGL 2 context.
pub fn compile(stage: Stage, source: &str, limits: &Limits) -> Shader {
    let fail = |error: Diagnostic| Shader {
        stage,
        compiled: false,
        log: diag::info_log(std::slice::from_ref(&error)),
        diagnostics: vec![error],
        tree: None,
        info: None,
        unsupported: None,
    };
    if source.len() > limits.source_length {
        let units: usize = source.chars().map(char::len_utf16).sum();
        if units > limits.source_length {
            let message = format!(
                "the shader source is longer than the limit of {} characters",
                limits.source_length
            );
            return fail(Diagnostic::error(
                Location { string: 0, line: 1 },
                0,
                "",
                message,
            ));
        }
    }
    // A zero character ends the source (GLSL ES 3.00 §3.1; Chromium
    // compiles code with a zero after it, measured).
    let source = source.split('\0').next().unwrap_or_default();
    let mut parser = parser::Parser::new(source, stage, limits);
    let result = parser.run();
    let unsupported = parser.unsupported;
    let (tree, warnings, info) = parser.finish();
    let compiled = result.is_ok();
    let diagnostics = diag::select(warnings, result.err());
    Shader {
        stage,
        compiled,
        log: diag::info_log(&diagnostics),
        diagnostics,
        tree: compiled.then_some(tree),
        info: compiled.then_some(info),
        unsupported: if compiled { None } else { unsupported },
    }
}

/// The emitted text of one compiled shader without a link (ADR 0061
/// section 5), in the dialect of `limits`: vertex inputs at the locations
/// that a link without bindings gives (in declaration order where those
/// conflict). `None` for a shader that did not compile or whose page names
/// collide.
pub fn emit(shader: &Shader, limits: &Limits) -> Option<Emitted> {
    let (tree, info) = (shader.tree.as_ref()?, shader.info.as_ref()?);
    let side = link::Side { tree, info };
    let locations = match shader.stage {
        Stage::Vertex => {
            link::assign_attributes(side, &Bindings::new(), limits).unwrap_or_else(|_| {
                let inputs = info
                    .variables
                    .iter()
                    .filter(|v| v.global && !v.builtin && v.storage == types::Storage::In)
                    .count();
                (0..inputs as u32).collect()
            })
        }
        Stage::Fragment => Vec::new(),
    };
    emit::emit(
        tree,
        info,
        shader.stage,
        &locations,
        emit::Target::new(limits),
    )
    .ok()
}
