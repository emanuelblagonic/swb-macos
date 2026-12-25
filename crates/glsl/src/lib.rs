//! The shader checker of WebGL: GLSL ES 3.00 (ADR 0061) and GLSL ES 1.00
//! (ADR 0180 section 5).
//!
//! Every shader of a page goes through [`compile`] before the driver sees
//! it. The modules:
//!
//! - `chars`, `pp`, `token`, `parser`, `tree`: the front end. Characters and
//!   lines, the `#version` rule, the preprocessor, tokens, the parser into an
//!   arena tree.
//! - `limits`, `diag`: the limits against hostile shaders, and the info log
//!   in Chromium's form.
//! - `sema`, `types`: the semantic checks: types, scopes, qualifiers,
//!   precision, constant folding, statements, the built-in variables and
//!   functions; their results are in [`types::Info`].
//! - [`link`]: interface matching, attribute locations, the counting of
//!   GLSL ES 3.00 chapter 11 that Chromium does at link, and the
//!   reflection.
//! - `emit`, `names`: the emitted text of both shaders: new GLSL ES 3.00
//!   from the checked tree, with renamed names and the defensive transforms
//!   (ADR 0061 sections 4 and 5), or GLSL 4.10 for the OpenGL of macOS
//!   ([`Dialect`], ADR 0179).
//!
//! A shader without `#version 300 es` is GLSL ES 1.00 ([`Version`]): the
//! same front end with the keywords, built-ins and rules of that language
//! (`sema/essl1.rs`), the restrictions of its Appendix A as WebGL requires
//! them, and the same emitted text (GLSL ES 3.00 or GLSL 4.10).
//!
//! Specifications: GLSL ES 3.00 revision 6
//! (<https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>),
//! GLSL ES 1.00 revision 17
//! (<https://registry.khronos.org/OpenGL/specs/es/2.0/GLSL_ES_Specification_1.00.pdf>),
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
pub use limits::{Extensions, Limits};
pub use link::{
    ActiveAttribute, ActiveBlock, ActiveOutput, ActiveUniform, Bindings, BlockUniform, Program,
    link,
};
pub use names::{NameId, Names};

/// The shader stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// A vertex shader.
    Vertex,
    /// A fragment shader.
    Fragment,
}

/// The language version of a shader (GLSL ES 3.00 §3.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Version {
    /// GLSL ES 1.00: no `#version` directive, or `#version 100`.
    Es100,
    /// GLSL ES 3.00: `#version 300 es`.
    #[default]
    Es300,
}

/// The result of a compile.
#[derive(Clone, Debug)]
pub struct Shader {
    /// The stage that was compiled.
    pub stage: Stage,
    /// The language version of the source (of a source that failed before
    /// its version was known: GLSL ES 3.00).
    pub version: Version,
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
}

/// Checks one shader source. `limits` says whether the context is WebGL 1
/// and which shader extensions it enabled.
pub fn compile(stage: Stage, source: &str, limits: &Limits) -> Shader {
    let fail = |error: Diagnostic| Shader {
        stage,
        version: Version::default(),
        compiled: false,
        log: diag::info_log(std::slice::from_ref(&error)),
        diagnostics: vec![error],
        tree: None,
        info: None,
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
    let version = parser.version();
    let (tree, warnings, info) = parser.finish();
    let compiled = result.is_ok();
    let diagnostics = diag::select(warnings, result.err());
    Shader {
        stage,
        version,
        compiled,
        log: diag::info_log(&diagnostics),
        diagnostics,
        tree: compiled.then_some(tree),
        info: compiled.then_some(info),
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
