//! What the emitter does for a GLSL ES 1.00 shader (ADR 0180 section 5).
//! The text is GLSL ES 3.00, or the GLSL of the dialect, as for a GLSL ES
//! 3.00 shader: `attribute` and `varying` are `in` and `out` in the tree
//! already, and the built-in functions have their names of GLSL ES 3.00 in
//! the checks' results (`texture2D` is `texture`). This module has the
//! rest:
//!
//! - **Fragment colors.** `gl_FragColor` is the output `_oc` at location
//!   0. `gl_FragData` is the output array `_od` at location 0, with as
//!   many elements as the checks gave it (one, or `MAX_DRAW_BUFFERS` in a
//!   WebGL 1 context with `WEBGL_draw_buffers`). `gl_FragDepthEXT` is
//!   `gl_FragDepth`. The outputs start at zero, as those of a GLSL ES 3.00
//!   shader do.
//! - **Every draw buffer** (`Info::broadcast`): the color of a shader that
//!   enables `GL_EXT_draw_buffers` and writes `gl_FragColor`, and element
//!   0 of `gl_FragData` of a shader that does not enable it, go to every
//!   draw buffer (the extension; Chromium, measured). Then `gl_FragColor`
//!   is `_oc[0]` of an output array, the page's `main` gets the name of a
//!   user function, and a `main` of the emitter calls it and copies
//!   element 0 to the other elements. A `return` in the page's `main`
//!   comes back to the copy; a `discard` ends the shader as it must.
//! - **A fragment color at a variable index.** GLSL ES 1.00 takes an
//!   element of `gl_FragData`, and a component of `gl_FragColor`, at a
//!   loop index (Appendix A; a WebGL 2 context wants a constant). GLSL ES
//!   3.00 does not take the element: "Fragment shader outputs declared as
//!   arrays may only be indexed by a constant integral expression"
//!   (§4.3.6), and the checker, as Chromium, refuses the component of an
//!   output vector too. GLSL 4.10 has no such rule. For
//!   [`Dialect::Es300`] the page's code of a shader with such an index
//!   writes the plain global `_ov` in place of the output, and the `main`
//!   of the emitter copies it to the output after the page's `main`,
//!   with constant indices (for every draw buffer the color, or element
//!   0, when the color goes to all). So the text passes the checker
//!   again. A shader that has only constant indices keeps its text.
//! - **Built-in constants** are written as their values of the checks: a
//!   WebGL 1 context has its own limits, and the driver's constants are
//!   those of another version of the language.
//! - **Global initializers** that are not constant expressions (GLSL ES
//!   1.00 allows uniforms and other globals in them, with a warning) are
//!   assignments at the start of `main`, in the order of the declarations:
//!   GLSL ES 3.00 has no such initializers.
//! - **Sampler arrays.** GLSL ES 1.00 takes an element of a sampler array
//!   at an index that is no constant expression (Appendix A: a loop
//!   index; WebGL lets a vertex shader index a uniform with any
//!   expression). GLSL ES 3.00 does not (§4.1.7.1), GLSL 4.10 does. For
//!   [`Dialect::Es300`] a texture function with such an element as its
//!   sampler is a call of a helper, which selects the element with one
//!   `if` for each. The helper stands before the function that calls it
//!   first: it names the uniform. In another place (an argument of a user
//!   function) the emission fails.
//!
//! <https://registry.khronos.org/OpenGL/specs/es/2.0/GLSL_ES_Specification_1.00.pdf>,
//! <https://registry.khronos.org/OpenGL/extensions/EXT/EXT_draw_buffers.txt>

use std::fmt::Write as _;

use std::cell::Cell;
use std::collections::HashMap;

use super::{Dialect, Emitter, Target};
use crate::tree::{DeclKind, ExprId, ExprKind, External, Tree, VarDecl};
use crate::types::{Base, Info, Storage, Target as Resolved, Variable};
use crate::{Stage, Version};

/// The state of the emission of a GLSL ES 1.00 shader.
#[derive(Default)]
pub(super) struct State {
    /// Where the function that is being written starts in the text.
    pub(super) function_start: Option<usize>,
    /// The helper of each texture function, sampler array and list of
    /// argument types.
    element_helpers: HashMap<String, String>,
    /// Set when an element of a sampler array could not be written.
    pub(super) sampler_index: Cell<bool>,
    /// The page's code writes its fragment color through a plain global
    /// ([`copies_color`]).
    pub(super) copied: bool,
}

impl State {
    /// The state at the start; `copied`: [`copies_color`].
    pub(super) fn new(copied: bool) -> Self {
        Self {
            copied,
            ..Self::default()
        }
    }
}

/// The emitted name of `gl_FragColor` and of `gl_FragData`.
const COLOR: &str = "_oc";
const DATA: &str = "_od";
/// The plain global that stands for `gl_FragColor` or `gl_FragData` in
/// the page's code of a shader that indexes it with a variable.
const VALUES: &str = "_ov";

/// Whether the page's code writes its fragment color through a plain
/// global that the `main` of the emitter copies to the output: a GLSL ES
/// 1.00 fragment shader for [`Dialect::Es300`] that takes an element of
/// `gl_FragData`, or a component of `gl_FragColor`, at an index that is
/// no constant expression, in any function. These are the index
/// expressions that the checker refuses in a GLSL ES 3.00 shader ("array
/// indexes for fragment outputs must be constant integral expressions").
pub(super) fn copies_color(tree: &Tree, info: &Info, stage: Stage, target: Target<'_>) -> bool {
    let fragment = info.version == Version::Es100 && stage == Stage::Fragment;
    if !fragment || target.dialect != Dialect::Es300 {
        return false;
    }
    let color = |a: ExprId| {
        let name = tree.exprs.get(a.index()).map(|e| &e.kind);
        let variable = match info.exprs.get(a.index()).and_then(|t| t.target) {
            Some(Resolved::Variable(v)) => info.variables.get(v as usize),
            _ => None,
        };
        matches!(name, Some(ExprKind::Ident(_)))
            && variable.is_some_and(|v| {
                v.builtin && matches!(v.name.as_str(), "gl_FragColor" | "gl_FragData")
            })
    };
    let constant = |i: ExprId| info.exprs.get(i.index()).is_some_and(|t| t.constant);
    tree.exprs.iter().any(|e| match e.kind {
        ExprKind::Index(a, i) => color(a) && !constant(i),
        _ => false,
    })
}

/// Whether the emitter writes its own `main` around the page's.
fn wraps_main(info: &Info, stage: Stage, copied: bool) -> bool {
    let broadcast = info.version == Version::Es100 && stage == Stage::Fragment && info.broadcast;
    broadcast || copied
}

/// The emitted names of the user functions: `main` keeps its name unless
/// the emitter writes its own `main` around the page's.
pub(super) fn function_names(info: &Info, stage: Stage, copied: bool) -> Vec<String> {
    let functions = info.functions.iter().enumerate();
    functions
        .map(|(i, f)| {
            if f.name == "main" && !wraps_main(info, stage, copied) {
                "main".to_owned()
            } else {
                format!("_f{i}")
            }
        })
        .collect()
}

/// The emitted text of a built-in variable of a GLSL ES 1.00 shader that
/// is not its own name; `None` for the others and for GLSL ES 3.00.
/// `copied`: [`copies_color`].
pub(super) fn builtin_name(
    info: &Info,
    v: &Variable,
    target: Target<'_>,
    copied: bool,
) -> Option<String> {
    if info.version != Version::Es100 {
        return None;
    }
    let l = target.limits;
    let value = match v.name.as_str() {
        "gl_FragColor" | "gl_FragData" if copied => return Some(VALUES.to_owned()),
        "gl_FragColor" if info.broadcast => return Some(format!("{COLOR}[0]")),
        "gl_FragColor" => return Some(COLOR.to_owned()),
        "gl_FragData" => return Some(DATA.to_owned()),
        "gl_FragDepthEXT" => return Some("gl_FragDepth".to_owned()),
        "gl_MaxVertexAttribs" => l.max_vertex_attribs,
        "gl_MaxVertexUniformVectors" => l.max_vertex_uniform_vectors,
        "gl_MaxVaryingVectors" => l.max_varying_vectors,
        "gl_MaxVertexTextureImageUnits" => l.max_vertex_texture_image_units,
        "gl_MaxCombinedTextureImageUnits" => l.max_combined_texture_image_units,
        "gl_MaxTextureImageUnits" => l.max_texture_image_units,
        "gl_MaxFragmentUniformVectors" => l.max_fragment_uniform_vectors,
        "gl_MaxDrawBuffers" => l.essl1_max_draw_buffers(),
        _ => return None,
    };
    Some(value.to_string())
}

impl Emitter<'_> {
    fn essl1(&self) -> bool {
        self.info.version == Version::Es100
    }

    /// A built-in fragment color that the shader names.
    fn color(&self, name: &str) -> Option<&Variable> {
        let fragment = self.essl1() && self.stage == Stage::Fragment;
        let mut all = self.info.variables.iter().filter(|_| fragment);
        all.find(|v| v.builtin && v.storage == Storage::Out && v.name == name)
    }

    /// The number of draw buffers that the color of the shader goes to
    /// when it goes to all.
    fn buffers(&self) -> u32 {
        self.info.frag_data_size.max(1)
    }

    /// The declarations of the fragment colors.
    pub(super) fn essl1_outputs(&self) -> String {
        let mut out = String::new();
        if self.color("gl_FragColor").is_some() {
            let size = if self.info.broadcast {
                format!("[{}]", self.buffers())
            } else {
                String::new()
            };
            let _ = writeln!(out, "layout(location = 0) out mediump vec4 {COLOR}{size};");
            if self.essl1.copied {
                let _ = writeln!(out, "mediump vec4 {VALUES};");
            }
        }
        if self.color("gl_FragData").is_some() {
            let n = self.buffers();
            let _ = writeln!(out, "layout(location = 0) out mediump vec4 {DATA}[{n}];");
            if self.essl1.copied {
                let _ = writeln!(out, "mediump vec4 {VALUES}[{n}];");
            }
        }
        out
    }

    /// The emitted name of `gl_FragData` in the page's code.
    fn data(&self) -> &'static str {
        if self.essl1.copied { VALUES } else { DATA }
    }

    /// The start of `main`: the fragment colors at zero, then the global
    /// initializers that are not constant expressions.
    pub(super) fn essl1_prologue(&mut self) {
        if !self.essl1() {
            return;
        }
        if self.color("gl_FragColor").is_some() {
            let elements = match (self.essl1.copied, self.info.broadcast) {
                (true, _) => {
                    self.line(&format!("{VALUES} = vec4(0.0);"));
                    0
                }
                (false, true) => self.buffers(),
                (false, false) => {
                    self.line(&format!("{COLOR} = vec4(0.0);"));
                    0
                }
            };
            for k in 0..elements {
                self.line(&format!("{COLOR}[{k}] = vec4(0.0);"));
            }
        }
        if self.color("gl_FragData").is_some() {
            let data = self.data();
            for k in 0..self.buffers() {
                self.line(&format!("{data}[{k}] = vec4(0.0);"));
            }
        }
        if self.color("gl_FragDepthEXT").is_some() {
            self.line("gl_FragDepth = 0.0;");
        }
        let tree = self.tree;
        for &ext in &tree.external {
            let External::Decl(d) = ext else {
                continue;
            };
            let DeclKind::Variables { vars, .. } = &tree.decl(d).kind else {
                continue;
            };
            for x in vars {
                if let Some(init) = x.init.filter(|_| self.late_initializer(x)) {
                    let value = self.expr(init, 2);
                    let text = format!("{} = {value};", self.var_names[x.var as usize]);
                    self.line(&text);
                }
            }
        }
    }

    /// Whether the initializer of a global declarator is an assignment at
    /// the start of `main`: a global of a GLSL ES 1.00 shader whose
    /// initializer is no constant expression.
    pub(super) fn late_initializer(&self, x: &VarDecl) -> bool {
        let Some(init) = x.init else {
            return false;
        };
        let global = self
            .info
            .variables
            .get(x.var as usize)
            .is_some_and(|v| v.global && v.storage == Storage::Temporary);
        let constant = self
            .info
            .exprs
            .get(init.index())
            .is_some_and(|t| t.constant);
        self.essl1() && global && !constant
    }

    /// Whether `a[i]` is an element of a sampler array that GLSL ES 3.00
    /// does not have: the index is no constant expression.
    pub(super) fn variable_sampler_index(&self, a: ExprId, i: ExprId) -> bool {
        let info = |e: ExprId| self.info.exprs.get(e.index());
        let sampler =
            info(a).is_some_and(|t| matches!(t.ty.base, Base::Sampler(_)) && t.ty.array.is_some());
        let constant = info(i).is_some_and(|t| t.constant);
        self.essl1() && self.target.dialect == Dialect::Es300 && sampler && !constant
    }

    /// The helper for the call `e` of the texture function `name` whose
    /// sampler is such an element of a uniform array, and the index
    /// expression. `None` for every other call.
    pub(super) fn sampler_element_helper(
        &mut self,
        call: ExprId,
        name: &str,
        args: &[ExprId],
    ) -> Option<(String, ExprId)> {
        let (&first, rest) = args.split_first()?;
        let ExprKind::Index(sampler, index) = self.tree.expr(first).kind else {
            return None;
        };
        if !self.variable_sampler_index(sampler, index) {
            return None;
        }
        let array = self.info.exprs.get(sampler.index())?;
        let (Some(Resolved::Variable(var)), Some(size)) = (array.target, array.ty.array) else {
            return None;
        };
        let uniform = self.var_names.get(var as usize)?.clone();
        let ret = self.info.exprs.get(call.index())?;
        let ret = self.full_type(ret.ty.base, ret.precision);
        let (mut key, mut params, mut names) =
            (format!("{name} {uniform}"), String::new(), String::new());
        for (k, &arg) in rest.iter().enumerate() {
            let info = self.info.exprs.get(arg.index())?;
            let ty = self.full_type(info.ty.base, info.precision);
            let _ = write!(key, ", {ty}");
            let _ = write!(params, ", {ty} _p{k}");
            let _ = write!(names, ", _p{k}");
        }
        if let Some(helper) = self.essl1.element_helpers.get(&key) {
            return Some((helper.clone(), index));
        }
        let start = self.essl1.function_start?;
        let helper = format!("_e{}", self.essl1.element_helpers.len());
        let mut text = format!("{ret} {helper}(highp int _i{params}) {{\n");
        for k in 0..size.saturating_sub(1) {
            let test = if k == 0 { "<=" } else { "==" };
            let _ = writeln!(
                text,
                "  if (_i {test} {k}) {{ return {name}({uniform}[{k}]{names}); }}"
            );
        }
        let last = size.saturating_sub(1);
        let _ = writeln!(text, "  return {name}({uniform}[{last}]{names});\n}}");
        self.out.insert_str(start, &text);
        self.essl1.function_start = Some(start + text.len());
        self.essl1.element_helpers.insert(key, helper.clone());
        Some((helper, index))
    }

    /// The `main` of the emitter. For a shader whose color goes to every
    /// draw buffer it calls the page's `main` and copies element 0; for a
    /// shader whose code writes the color through a plain global it copies
    /// that to the output (every way out of the page's `main` but a
    /// `discard` comes back here).
    pub(super) fn essl1_main(&self) -> String {
        if !wraps_main(self.info, self.stage, self.essl1.copied) {
            return String::new();
        }
        let mut names = self.info.functions.iter().zip(&self.fn_names);
        let Some((_, page_main)) = names.find(|(f, _)| f.name == "main" && f.defined) else {
            return String::new();
        };
        let color = self.color("gl_FragColor").is_some();
        let array = if color { COLOR } else { DATA };
        let all = self.info.broadcast;
        let mut out = format!("void main() {{\n  {page_main}();\n");
        if !self.essl1.copied {
            for k in 1..self.buffers() {
                let _ = writeln!(out, "  {array}[{k}] = {array}[0];");
            }
        } else if color && !all {
            let _ = writeln!(out, "  {COLOR} = {VALUES};");
        } else {
            // The output is an array: the color or element 0 for every
            // draw buffer, else element by element.
            for k in 0..self.buffers() {
                let from = match (color, all) {
                    (true, _) => VALUES.to_owned(),
                    (false, true) => format!("{VALUES}[0]"),
                    (false, false) => format!("{VALUES}[{k}]"),
                };
                let _ = writeln!(out, "  {array}[{k}] = {from};");
            }
        }
        out.push_str("}\n");
        out
    }
}

#[cfg(test)]
mod tests {
    use crate::{Dialect, Extensions, Limits, Stage, compile};

    fn webgl1() -> Limits {
        Limits {
            webgl1: true,
            max_draw_buffers: 4,
            extensions: Extensions {
                standard_derivatives: true,
                shader_texture_lod: true,
                frag_depth: true,
                draw_buffers: true,
            },
            ..Limits::default()
        }
    }

    /// The emitted text of a GLSL ES 1.00 shader. The GLSL ES 3.00 text
    /// compiles again.
    #[track_caller]
    fn emitted(stage: Stage, src: &str, limits: &Limits) -> String {
        let s = compile(stage, src, limits);
        assert!(s.compiled, "{}", s.log);
        let e = crate::emit(&s, limits).expect("emitted");
        if limits.dialect == Dialect::Es300 {
            let again = compile(stage, &e.text, &Limits::default());
            assert!(again.compiled, "{}\n{}", again.log, e.text);
        }
        e.text
    }

    fn apple() -> Limits {
        Limits {
            dialect: Dialect::AppleGl410,
            ..webgl1()
        }
    }

    #[track_caller]
    fn has(text: &str, part: &str) {
        assert!(text.contains(part), "{part:?} is not in\n{text}");
    }

    #[track_caller]
    fn lacks(text: &str, part: &str) {
        assert!(!text.contains(part), "{part:?} is in\n{text}");
    }

    /// The text after the version line, which is equal in both dialects
    /// for these shaders.
    #[track_caller]
    fn both(stage: Stage, src: &str) -> String {
        let es = emitted(stage, src, &webgl1());
        let gl = emitted(stage, src, &apple());
        let body = |t: &str| t.split_once('\n').map(|(_, b)| b.to_owned());
        assert!(es.starts_with("#version 300 es\n"), "{es}");
        assert!(gl.starts_with("#version 410 core\n"), "{gl}");
        assert_eq!(body(&es), body(&gl));
        es
    }

    #[test]
    fn attributes_varyings_and_constants() {
        let t = both(
            Stage::Vertex,
            "attribute vec4 a; attribute vec2 uv; varying vec2 v; uniform mat4 m;\nvoid main() { v = uv; gl_Position = m * a; gl_PointSize = float(gl_MaxVertexAttribs + gl_MaxDrawBuffers); }",
        );
        has(&t, "layout(location = 0) in highp vec4 _a0;");
        has(&t, "layout(location = 1) in highp vec2 _a1;");
        has(&t, "out highp vec2 _uv;");
        // The limits of the context, not the driver's constants.
        has(&t, "gl_PointSize = float(16 + 4);");
        let t = both(
            Stage::Fragment,
            "precision mediump float; varying vec2 v;\nvoid main() { gl_FragColor = vec4(v, float(gl_MaxTextureImageUnits), 1.0); }",
        );
        has(&t, "in mediump vec2 _uv;");
        has(&t, "layout(location = 0) out mediump vec4 _oc;");
        has(
            &t,
            "void main() {\n  _oc = vec4(0.0);\n  _oc = vec4(_uv, float(32), 1.0);",
        );
    }

    #[test]
    fn texture_functions_have_their_names_of_glsl_es_300() {
        let t = both(
            Stage::Fragment,
            "#extension GL_EXT_shader_texture_lod : enable\n#extension GL_OES_standard_derivatives : enable\nprecision mediump float; varying vec2 v; uniform sampler2D s; uniform samplerCube c;\nvoid main() { gl_FragColor = texture2D(s, v) + texture2D(s, v, 1.0) + textureCube(c, vec3(v, 1.0)) + texture2DProj(s, vec3(v, 1.0)) + texture2DProj(s, vec4(v, 0.0, 1.0)) + texture2DLodEXT(s, v, 0.0) + texture2DProjLodEXT(s, vec3(v, 1.0), 0.0) + textureCubeLodEXT(c, vec3(v, 1.0), 0.0) + texture2DGradEXT(s, v, dFdx(v), dFdy(v)) + texture2DProjGradEXT(s, vec3(v, 1.0), v, v) + textureCubeGradEXT(c, vec3(v, 1.0), vec3(v, 0.0), vec3(v, 0.0)) + vec4(fwidth(v.x)); }",
        );
        has(
            &t,
            "texture(_us, _uv) + texture(_us, _uv, 1.0) + texture(_uc, vec3(_uv, 1.0))",
        );
        has(
            &t,
            "textureProj(_us, vec3(_uv, 1.0)) + textureProj(_us, vec4(_uv, 0.0, 1.0))",
        );
        has(
            &t,
            "textureLod(_us, _uv, 0.0) + textureProjLod(_us, vec3(_uv, 1.0), 0.0) + textureLod(_uc, vec3(_uv, 1.0), 0.0)",
        );
        has(
            &t,
            "textureGrad(_us, _uv, dFdx(_uv), dFdy(_uv)) + textureProjGrad(_us, vec3(_uv, 1.0), _uv, _uv)",
        );
        has(
            &t,
            "textureGrad(_uc, vec3(_uv, 1.0), vec3(_uv, 0.0), vec3(_uv, 0.0)) + vec4(fwidth(_uv.x))",
        );
        lacks(&t, "texture2D");
        lacks(&t, "EXT");
        // The vertex functions with a level of detail.
        let t = both(
            Stage::Vertex,
            "uniform sampler2D s; uniform samplerCube c; attribute vec2 a;\nvoid main() { gl_Position = texture2DLod(s, a, 0.0) + texture2DProjLod(s, vec3(a, 1.0), 0.0) + textureCubeLod(c, vec3(a, 1.0), 0.0); }",
        );
        has(
            &t,
            "textureLod(_us, _a0, 0.0) + textureProjLod(_us, vec3(_a0, 1.0), 0.0) + textureLod(_uc, vec3(_a0, 1.0), 0.0)",
        );
    }

    #[test]
    fn frag_data_and_frag_depth() {
        // With the directive: the array of the context's draw buffers.
        let t = both(
            Stage::Fragment,
            "#extension GL_EXT_draw_buffers : require\n#extension GL_EXT_frag_depth : enable\nprecision mediump float;\nvoid main() { gl_FragData[0] = vec4(1.0); gl_FragData[1] = vec4(0.5); gl_FragDepthEXT = 0.25; }",
        );
        has(&t, "layout(location = 0) out mediump vec4 _od[4];");
        has(
            &t,
            "void main() {\n  _od[0] = vec4(0.0);\n  _od[1] = vec4(0.0);\n  _od[2] = vec4(0.0);\n  _od[3] = vec4(0.0);\n  gl_FragDepth = 0.0;\n  _od[0] = vec4(1.0);\n  _od[1] = vec4(0.5);\n  gl_FragDepth = 0.25;",
        );
        lacks(&t, "_f0");
        // A WebGL 2 context, and a WebGL 1 context without the extension:
        // one element.
        for limits in [
            Limits::default(),
            Limits {
                extensions: Extensions::default(),
                ..webgl1()
            },
        ] {
            let t = emitted(
                Stage::Fragment,
                "precision mediump float;\nvoid main() { gl_FragData[0] = vec4(1.0); }",
                &limits,
            );
            has(&t, "layout(location = 0) out mediump vec4 _od[1];");
            has(
                &t,
                "void main() {\n  _od[0] = vec4(0.0);\n  _od[0] = vec4(1.0);",
            );
        }
    }

    /// GLSL ES 3.00 takes an element of an output array at a constant
    /// index only (§4.3.6): `gl_FragData` at a loop index goes through a
    /// plain array. `emitted` compiles the GLSL ES 3.00 text again with
    /// the checker, which has that rule.
    #[test]
    fn frag_data_at_a_variable_index() {
        let src = "#extension GL_EXT_draw_buffers : require\nprecision mediump float; uniform float u;\nvoid main() { for (int i = 0; i < 4; i++) { gl_FragData[i] = vec4(float(i)); } if (u > 1.0) return; if (u < 0.0) discard; gl_FragData[1] = vec4(u); }";
        // GLSL 4.10 has the element: the index is clamped.
        let t = emitted(Stage::Fragment, src, &apple());
        has(&t, "_od[clamp(_l1, 0, 3)] = vec4(float(_l1));");
        has(&t, "void main() {\n  _od[0] = vec4(0.0);");
        lacks(&t, "_ov");
        lacks(&t, "_f0");
        // GLSL ES 3.00: the page's code writes `_ov`, and every way out of
        // its `main` but the `discard` comes to the copy.
        let t = emitted(Stage::Fragment, src, &webgl1());
        has(
            &t,
            "layout(location = 0) out mediump vec4 _od[4];\nmediump vec4 _ov[4];\n",
        );
        has(
            &t,
            "void _f0() {\n  _ov[0] = vec4(0.0);\n  _ov[1] = vec4(0.0);\n  _ov[2] = vec4(0.0);\n  _ov[3] = vec4(0.0);\n  for (mediump int _l1 = 0; _l1 < 4; _l1++)\n  {\n    _ov[clamp(_l1, 0, 3)] = vec4(float(_l1));\n  }\n  if (_uu > 1.0)\n  {\n    return;\n  }\n  if (_uu < 0.0)\n  {\n    discard;\n  }\n  _ov[1] = vec4(_uu);\n}\n",
        );
        has(
            &t,
            "void main() {\n  _f0();\n  _od[0] = _ov[0];\n  _od[1] = _ov[1];\n  _od[2] = _ov[2];\n  _od[3] = _ov[3];\n}\n",
        );
        lacks(&t, "_od[clamp");
        // Without the directive the color goes to every draw buffer:
        // element 0 of the plain array.
        let src = "precision mediump float;\nvoid main() { for (int i = 0; i < 1; i++) { gl_FragData[i] = vec4(1.0); } }";
        let t = emitted(Stage::Fragment, src, &webgl1());
        has(&t, "_ov[clamp(_l0, 0, 3)] = vec4(1.0);");
        has(
            &t,
            "void main() {\n  _f0();\n  _od[0] = _ov[0];\n  _od[1] = _ov[0];\n  _od[2] = _ov[0];\n  _od[3] = _ov[0];\n}\n",
        );
        // A context without the extension: one element.
        let limits = Limits {
            extensions: Extensions::default(),
            ..webgl1()
        };
        let t = emitted(Stage::Fragment, src, &limits);
        has(
            &t,
            "layout(location = 0) out mediump vec4 _od[1];\nmediump vec4 _ov[1];\n",
        );
        has(&t, "_ov[clamp(_l0, 0, 0)] = vec4(1.0);");
        has(&t, "void main() {\n  _f0();\n  _od[0] = _ov[0];\n}\n");
        // The variable index in another function: every `gl_FragData` of
        // the shader is the plain array, also at a constant index.
        let src = "#extension GL_EXT_draw_buffers : require\nprecision mediump float; const int N = 2;\nvoid f() { for (int i = 0; i < 2; i++) { gl_FragData[i] = gl_FragData[N] + vec4(0.5); } }\nvoid main() { gl_FragData[N] = vec4(1.0); gl_FragData[0] = vec4(0.25); f(); }";
        let t = emitted(Stage::Fragment, src, &webgl1());
        has(
            &t,
            "_ov[clamp(_l1, 0, 3)] = _ov[clamp(_l0, 0, 3)] + vec4(0.5);",
        );
        has(
            &t,
            "  _ov[clamp(_l0, 0, 3)] = vec4(1.0);\n  _ov[0] = vec4(0.25);\n  _f0();\n}",
        );
        has(&t, "void main() {\n  _f1();\n  _od[0] = _ov[0];");
        lacks(&t, "_od[clamp");
        // Constant indices only, literals or not: the output itself, the
        // same text in both dialects.
        let src = "#extension GL_EXT_draw_buffers : require\nprecision mediump float; const int N = 2;\nvoid main() { gl_FragData[N] = vec4(1.0); gl_FragData[N + 1] = vec4(0.5); }";
        let t = both(Stage::Fragment, src);
        has(
            &t,
            "  _od[clamp(_l0, 0, 3)] = vec4(1.0);\n  _od[clamp(_l0 + 1, 0, 3)] = vec4(0.5);\n}",
        );
        lacks(&t, "_ov");
        lacks(&t, "_f0");
    }

    /// A component of `gl_FragColor` at a loop index: the checker refuses
    /// `o[i]` of an output vector in a GLSL ES 3.00 shader, so the text
    /// for GLSL ES 3.00 has it on a plain global too.
    #[test]
    fn frag_color_at_a_variable_index() {
        let src = "precision mediump float; uniform float u;\nvoid main() { for (int i = 0; i < 4; i++) { gl_FragColor[i] = u; } if (u > 1.0) discard; float x = gl_FragColor[1]; gl_FragColor.xyz[0] = x; }";
        let t = emitted(Stage::Fragment, src, &apple());
        has(&t, "_oc[clamp(_l1, 0, 3)] = _uu;");
        lacks(&t, "_ov");
        let t = emitted(Stage::Fragment, src, &webgl1());
        has(
            &t,
            "layout(location = 0) out mediump vec4 _oc;\nmediump vec4 _ov;\n",
        );
        has(
            &t,
            "void _f0() {\n  _ov = vec4(0.0);\n  for (mediump int _l1 = 0; _l1 < 4; _l1++)\n  {\n    _ov[clamp(_l1, 0, 3)] = _uu;\n  }\n",
        );
        has(&t, "discard;");
        has(&t, "void main() {\n  _f0();\n  _oc = _ov;\n}\n");
        lacks(&t, "_oc[");
        // With the directive the color goes to every draw buffer.
        let src = "#extension GL_EXT_draw_buffers : require\nprecision mediump float;\nvoid main() { for (int i = 0; i < 4; i++) { gl_FragColor[i] = 0.5; } }";
        let t = emitted(Stage::Fragment, src, &webgl1());
        has(
            &t,
            "layout(location = 0) out mediump vec4 _oc[4];\nmediump vec4 _ov;\n",
        );
        has(&t, "void _f0() {\n  _ov = vec4(0.0);\n  for");
        has(
            &t,
            "void main() {\n  _f0();\n  _oc[0] = _ov;\n  _oc[1] = _ov;\n  _oc[2] = _ov;\n  _oc[3] = _ov;\n}\n",
        );
        // Constant indices and swizzles: the output itself, the same text
        // in both dialects.
        let src = "precision mediump float;\nvoid main() { gl_FragColor[1] = 0.5; gl_FragColor.xy[1] = 0.25; }";
        let t = both(Stage::Fragment, src);
        has(&t, "void main() {\n  _oc = vec4(0.0);\n  _oc[1] = 0.5;");
        lacks(&t, "_ov");
    }

    #[test]
    fn a_color_for_every_draw_buffer() {
        // `gl_FragColor` with the directive.
        let t = both(
            Stage::Fragment,
            "#extension GL_EXT_draw_buffers : require\nprecision mediump float; uniform float u;\nvoid main() { if (u > 1.0) return; gl_FragColor = vec4(u); }",
        );
        has(&t, "layout(location = 0) out mediump vec4 _oc[4];");
        has(
            &t,
            "void _f0() {\n  _oc[0] = vec4(0.0);\n  _oc[1] = vec4(0.0);\n  _oc[2] = vec4(0.0);\n  _oc[3] = vec4(0.0);\n  if (_uu > 1.0)\n  {\n    return;\n  }\n  _oc[0] = vec4(_uu);\n}",
        );
        has(
            &t,
            "void main() {\n  _f0();\n  _oc[1] = _oc[0];\n  _oc[2] = _oc[0];\n  _oc[3] = _oc[0];\n}",
        );
        // `gl_FragData[0]` without the directive, in a context that has
        // the extension.
        let t = both(
            Stage::Fragment,
            "precision mediump float;\nvoid main() { gl_FragData[0] = vec4(1.0); }",
        );
        has(&t, "layout(location = 0) out mediump vec4 _od[4];");
        has(
            &t,
            "void main() {\n  _f0();\n  _od[1] = _od[0];\n  _od[2] = _od[0];\n  _od[3] = _od[0];\n}",
        );
        // Without the directive `gl_FragColor` is one output.
        let t = both(
            Stage::Fragment,
            "precision mediump float;\nvoid main() { gl_FragColor = vec4(1.0); }",
        );
        has(&t, "layout(location = 0) out mediump vec4 _oc;");
        lacks(&t, "_f0");
    }

    #[test]
    fn global_initializers_that_are_not_constant() {
        let t = both(
            Stage::Fragment,
            "precision mediump float; uniform float u; float a = u * 2.0; float b = a + 1.0; const float c = 3.0; float d = c;\nvoid main() { gl_FragColor = vec4(a, b, c, d); }",
        );
        has(&t, "mediump float _l1 = 0.0;\nmediump float _l2 = 0.0;");
        has(
            &t,
            "void main() {\n  _oc = vec4(0.0);\n  _l1 = _uu * 2.0;\n  _l2 = _l1 + 1.0;\n  _oc = ",
        );
        // A constant initializer stays where it is.
        has(
            &t,
            "const mediump float _l3 = 3.0;\nmediump float _l4 = _l3;",
        );
    }

    /// A sequence of constant expressions is a constant expression in
    /// GLSL ES 1.00 only: the text has its last operand. An empty
    /// declarator before a list declares nothing.
    #[test]
    fn constant_sequences_and_empty_declarators() {
        let src = "const float c = (0.2, 0.5);\nfloat, e;\nstruct S { float f; }, s;\n\
            void main() { float a[(2, 3)]; a[2] = c; e = 1.0; s.f = e; gl_Position = vec4(a[2] + s.f); }";
        let text = both(Stage::Vertex, src);
        has(&text, "const highp float _l0 = (0.5);");
        has(&text, "highp float _l1 = 0.0;");
        has(&text, "highp float _l3[3] = ");
        lacks(&text, "0.2");
    }

    #[test]
    fn inactive_attributes_have_no_location() {
        let limits = webgl1();
        let v = compile(
            Stage::Vertex,
            "attribute vec4 a; attribute vec4 unused; attribute vec4 b;\nvoid main() { gl_Position = a + b; }",
            &limits,
        );
        let f = compile(
            Stage::Fragment,
            "void main() { gl_FragColor = vec4(1.0); }",
            &limits,
        );
        let p = crate::link(&v, &f, &crate::Bindings::new(), &limits);
        assert!(p.linked, "{}", p.log);
        let text = &p.vertex.as_ref().expect("vertex").text;
        has(
            text,
            "layout(location = 0) in highp vec4 _a0;\nin highp vec4 _a1;\nlayout(location = 1) in highp vec4 _a2;",
        );
        assert_eq!(p.attrib_location("unused"), -1);
        assert_eq!(p.attrib_location("b"), 1);
    }

    #[test]
    fn sampler_arrays_with_a_variable_index() {
        let src = "precision mediump float; uniform sampler2D s[3]; uniform samplerCube c[2]; varying vec2 v;\nvoid main() { vec4 t = vec4(0.0); for (int i = 0; i < 3; i++) { t += texture2D(s[i], v) + texture2D(s[i], v * 2.0) + texture2D(s[i], v, 1.0); }\nfor (int j = 0; j < 2; j++) { t += textureCube(c[j], vec3(v, 1.0)); } gl_FragColor = t + texture2D(s[2], v); }";
        // GLSL 4.10 has the element: the index is clamped.
        let t = emitted(Stage::Fragment, src, &apple());
        has(&t, "texture(_us[clamp(_l4, 0, 2)], _uv)");
        lacks(&t, "_e0");
        // GLSL ES 3.00 has not: one helper for each function, array and
        // list of argument types, before the function that calls it.
        let t = emitted(Stage::Fragment, src, &webgl1());
        has(
            &t,
            "lowp vec4 _e0(highp int _i, mediump vec2 _p0) {\n  if (_i <= 0) { return texture(_us[0], _p0); }\n  if (_i == 1) { return texture(_us[1], _p0); }\n  return texture(_us[2], _p0);\n}\n",
        );
        has(
            &t,
            "lowp vec4 _e1(highp int _i, mediump vec2 _p0, float _p1) {",
        );
        has(
            &t,
            "lowp vec4 _e2(highp int _i, mediump vec3 _p0) {\n  if (_i <= 0) { return texture(_uc[0], _p0); }\n  return texture(_uc[1], _p0);\n}\nvoid main() {",
        );
        has(
            &t,
            "_l3 += _e0(_l4, _uv) + _e0(_l4, _uv * 2.0) + _e1(_l4, _uv, 1.0);",
        );
        has(&t, "_l3 += _e2(_l5, vec3(_uv, 1.0));");
        // A constant index is no helper.
        has(&t, "texture(_us[2], _uv)");
        // In another place the emission fails: no text that the driver
        // refuses.
        let src = "precision mediump float; uniform sampler2D s[2];\nvec4 f(sampler2D x) { return texture2D(x, vec2(0.0)); }\nvoid main() { for (int i = 0; i < 2; i++) { gl_FragColor += f(s[i]); } }";
        let shader = compile(Stage::Fragment, src, &webgl1());
        assert!(shader.compiled, "{}", shader.log);
        assert!(crate::emit(&shader, &webgl1()).is_none());
        has(
            &emitted(Stage::Fragment, src, &apple()),
            "_f0(_us[clamp(_l2, 0, 1)])",
        );
    }
}
