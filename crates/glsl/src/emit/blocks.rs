//! Uniform blocks in the emitted text (GLSL ES 3.00 §4.3.7; ADR 0180).
//!
//! A block is written with `layout(std140)`, the only layout of WebGL 2
//! (§6.25), and with the matrix packing on each member that is a matrix or
//! a struct, so that the text does not depend on a default:
//!
//! ```glsl
//! layout(std140) uniform _bBlock {
//!   layout(row_major) highp mat4 _um;
//!   highp vec4 _uv[2];
//! } _uinstance[2];
//! ```
//!
//! The block is `_b` + the page's name (`_h` + a hash for a long name), so
//! both stages name it the same; the members and the instance are `_u` +
//! the page's name, as the uniforms. The link has checked that the blocks
//! of both stages match member by member (`link/blocks.rs`), so the two
//! texts declare the same block.

use std::fmt::Write as _;

use super::{Emitter, InterfaceKind, InterfaceVariable, array_suffix, fnv1a, interface_name};
use crate::types::{Base, Type};

/// The emitted name of a uniform block (ADR 0180).
pub(crate) fn block_name(name: &str) -> String {
    if name.len() <= 1000 {
        format!("_b{name}")
    } else {
        format!("_h{:016x}", fnv1a(name))
    }
}

impl Emitter<'_> {
    /// The declaration of the uniform block `index`.
    pub(super) fn block(&mut self, index: u32) {
        let Some(b) = self.info.blocks.get(index as usize) else {
            return;
        };
        let mut text = format!("layout(std140) uniform {} {{", block_name(&b.name));
        for m in &b.members {
            let packing = match m.ty.base {
                Base::Struct(_) | Base::Num { cols: 2.., .. } if m.row_major => {
                    "layout(row_major) "
                }
                Base::Struct(_) | Base::Num { cols: 2.., .. } => "layout(column_major) ",
                _ => "",
            };
            let _ = write!(
                text,
                " {packing}{} {}{};",
                self.full_type(m.ty.base, m.precision),
                interface_name(&m.name),
                array_suffix(m.ty)
            );
        }
        text.push_str(" }");
        if let Some(instance) = &b.instance {
            let ty = Type {
                base: Base::Block(index),
                array: b.array,
            };
            let _ = write!(text, " {}{}", interface_name(instance), array_suffix(ty));
        }
        text.push(';');
        self.line(&text);
    }

    /// The uniform blocks in the interface map: their names, for the check
    /// that no two page names give one emitted name.
    pub(super) fn block_interface(&self) -> Vec<InterfaceVariable> {
        (0u32..)
            .zip(&self.info.blocks)
            .map(|(i, b)| InterfaceVariable {
                name: b.name.clone(),
                emitted: block_name(&b.name),
                kind: InterfaceKind::Block,
                ty: Type::of(Base::Block(i)),
                precision: None,
                array: b.array,
                used: b.used(self.info),
                location: None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::block_name;
    use crate::{Bindings, Dialect, Limits, Stage, compile, link};

    const VS: &str = "#version 300 es\nin vec4 a;\nuniform Both { highp mat4 m; } both;\nvoid main() { gl_Position = both.m * a; }\n";
    const FS: &str = "#version 300 es\nprecision mediump float;\nout vec4 o;\nstruct S { mat2x3 t; float f; };\nlayout(std140, row_major) uniform Block { vec4 v[2]; layout(column_major) mat3 c; mat2 r; S s; int i; };\nuniform Both { highp mat4 m; } both;\nuniform Lights { vec4 color; } lights[2];\nuniform int at;\nvoid main() { o = v[at] + vec4(c[2], r[1].x) + vec4(s.t[1], s.f) + both.m[0] + lights[1].color + vec4(i); }\n";

    /// The emitted text of both shaders of the program of [`VS`] and
    /// [`FS`] in `dialect`.
    fn texts(dialect: Dialect) -> (String, String) {
        let limits = Limits {
            dialect,
            ..Limits::default()
        };
        let v = compile(Stage::Vertex, VS, &limits);
        let f = compile(Stage::Fragment, FS, &limits);
        assert!(v.compiled && f.compiled, "{} {}", v.log, f.log);
        let program = link(&v, &f, &Bindings::new(), &limits);
        assert!(program.linked, "{}", program.log);
        (
            program.vertex.expect("vertex").text,
            program.fragment.expect("fragment").text,
        )
    }

    #[track_caller]
    fn has(text: &str, part: &str) {
        assert!(text.contains(part), "{part:?} is not in\n{text}");
    }

    /// The declarations are the same text in both dialects: std140, the
    /// packing on every matrix and struct member, the renamed names.
    #[test]
    fn blocks_are_std140_with_the_packing_on_each_member() {
        for dialect in [Dialect::Es300, Dialect::AppleGl410] {
            let (vertex, fragment) = texts(dialect);
            let both =
                "layout(std140) uniform _bBoth { layout(column_major) highp mat4 _um; } _uboth;";
            has(&vertex, both);
            has(&fragment, both);
            has(
                &fragment,
                "layout(std140) uniform _bBlock { mediump vec4 _uv[2]; layout(column_major) mediump mat3 _uc; layout(row_major) mediump mat2 _ur; layout(row_major) _uS _us; mediump int _ui; };",
            );
            has(
                &fragment,
                "layout(std140) uniform _bLights { mediump vec4 _ucolor; } _ulights[2];",
            );
            // The members by their emitted names; a dynamic index into a
            // member array is clamped as every other index.
            has(&fragment, "_uv[clamp(_uat, 0, 1)]");
            has(&fragment, "_ulights[1]._ucolor");
            has(&fragment, "_uboth._um[0]");
            let header = match dialect {
                Dialect::Es300 => "#version 300 es\n",
                Dialect::AppleGl410 => "#version 410 core\n",
            };
            assert!(fragment.starts_with(header), "{fragment}");
        }
    }

    /// The GLSL ES text checks again and gives the same blocks, with the
    /// emitted names.
    #[test]
    fn the_emitted_blocks_link_again() {
        let limits = Limits::default();
        let link_texts = |vs: &str, fs: &str| {
            let v = compile(Stage::Vertex, vs, &limits);
            let f = compile(Stage::Fragment, fs, &limits);
            assert!(v.compiled && f.compiled, "{} {}\n{fs}", v.log, f.log);
            link(&v, &f, &Bindings::new(), &limits)
        };
        let first = link_texts(VS, FS);
        let (vertex, fragment) = texts(Dialect::Es300);
        let second = link_texts(&vertex, &fragment);
        assert!(second.linked, "{}", second.log);
        let blocks = |p: &crate::Program| -> Vec<(String, u32, usize, bool, bool)> {
            p.blocks
                .iter()
                .map(|b| {
                    (
                        b.name.clone(),
                        b.size,
                        b.uniforms.len(),
                        b.vertex,
                        b.fragment,
                    )
                })
                .collect()
        };
        let renamed: Vec<_> = first
            .blocks
            .iter()
            .map(|b| {
                (
                    b.emitted.clone(),
                    b.size,
                    b.uniforms.len(),
                    b.vertex,
                    b.fragment,
                )
            })
            .collect();
        assert_eq!(blocks(&second), renamed);
        let layout =
            |p: &crate::Program| -> Vec<_> { p.uniforms.iter().filter_map(|u| u.block).collect() };
        assert_eq!(layout(&second), layout(&first));
    }

    #[test]
    fn long_block_names_are_hashed() {
        assert_eq!(block_name("Block"), "_bBlock");
        let long = "B".repeat(1001);
        let name = block_name(&long);
        assert!(name.starts_with("_h") && name.len() == 18, "{name}");
        assert_ne!(name, block_name(&"C".repeat(1001)));
    }
}
