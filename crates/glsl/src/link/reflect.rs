//! The reflection of a linked program (ADR 0061 section 4; OpenGL ES
//! 3.0.6 §2.12.3, §2.12.5, §2.12.6): what `getActiveAttrib`,
//! `getActiveUniform`, `getAttribLocation`, `getUniformLocation` and
//! `getFragDataLocation` answer. The uniform blocks and their uniforms are
//! in `blocks.rs`.
//!
//! Active means statically used (`Variable::used`). Uniforms are listed by
//! leaf: an array of a basic type once as `name[0]` with its declared
//! size, a struct by member (`st.f`), an array of structs by element
//! (`s[1].f`), as OpenGL ES 3.0.6 §2.12.3 says and Chromium answers
//! (probe `reflection` and `link-rules`). Each entry keeps its emitted
//! name, which the GPU process resolves in the driver (ADR 0060 section
//! 3).

use std::collections::HashMap;

use super::{Program, Side, gl_type};
use crate::emit::interface_name;
use crate::sema::builtins::DEPTH_RANGE_MEMBERS;
use crate::types::{BUILTIN_DEPTH_RANGE, Base, Info, Scalar, Storage, Type, Variable};

/// An active vertex input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveAttribute {
    /// The page's name.
    pub name: String,
    /// The GL type enum.
    pub ty: u32,
    /// The size: 1 (vertex inputs are not arrays).
    pub size: u32,
    /// The location; `None` for `gl_VertexID` and `gl_InstanceID`, which
    /// Chromium lists with location -1 (measured).
    pub location: Option<u32>,
}

/// An active uniform entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveUniform {
    /// The page's name of the entry: `name[0]` for an array.
    pub name: String,
    /// The GL type enum.
    pub ty: u32,
    /// The array size, 1 for a value that is not an array.
    pub size: u32,
    /// The emitted name of the entry, without `[0]` for an array. Empty for
    /// an entry without a location ([`ActiveUniform::has_location`]).
    pub emitted: String,
    /// The entry is an array.
    pub array: bool,
    /// The place of the entry in its uniform block; `None` for a uniform
    /// of the default block. A uniform of a block has no location and no
    /// emitted name of its own.
    pub block: Option<BlockUniform>,
}

/// Where a uniform of a block is (OpenGL ES 3.0.6 §2.12.6, table 2.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockUniform {
    /// `UNIFORM_BLOCK_INDEX`: the index of the block, of its first element
    /// for an array of blocks.
    pub block: u32,
    /// `UNIFORM_OFFSET`, in bytes.
    pub offset: u32,
    /// `UNIFORM_ARRAY_STRIDE`: 0 for a value that is not an array.
    pub array_stride: u32,
    /// `UNIFORM_MATRIX_STRIDE`: 0 for a value that is not a matrix.
    pub matrix_stride: u32,
    /// `UNIFORM_IS_ROW_MAJOR`: a matrix stored by rows.
    pub row_major: bool,
}

impl ActiveUniform {
    /// Whether the page can set the uniform: it is in the default block and
    /// not one of the built-in `gl_DepthRange`.
    pub fn has_location(&self) -> bool {
        !self.emitted.is_empty()
    }

    /// The emitted name of one element, for the driver's
    /// `glGetUniformLocation`.
    pub fn emitted_element(&self, element: u32) -> String {
        if self.array {
            format!("{}[{element}]", self.emitted)
        } else {
            self.emitted.clone()
        }
    }
}

/// An active fragment output (statically written: an output that the
/// shader declares and never writes is not active).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveOutput {
    /// The page's name.
    pub name: String,
    /// The GL type enum of an element (`FLOAT_VEC4`, `INT`, ...): the draws
    /// check its class against the color buffers (WebGL 2 §5 "Fragment
    /// shader output types must match the color buffer", M23 step 5b3).
    pub ty: u32,
    /// The location of its first element.
    pub location: u32,
    /// The array size of an array.
    pub size: Option<u32>,
}

/// The reflection of two linked shaders; `locations` are the vertex
/// inputs' locations in declaration order.
pub(super) fn reflect(v: Side<'_>, f: Side<'_>, locations: &[u32]) -> Program {
    let mut attributes = Vec::new();
    for (k, (_, x)) in v.globals(Storage::In).enumerate() {
        if x.used {
            attributes.push(ActiveAttribute {
                name: x.name.clone(),
                ty: gl_type(x.ty),
                size: 1,
                location: locations.get(k).copied(),
            });
        }
    }
    for x in &v.info.variables {
        if x.builtin && x.used && x.storage == Storage::In {
            attributes.push(ActiveAttribute {
                name: x.name.clone(),
                ty: gl_type(x.ty),
                size: 1,
                location: None,
            });
        }
    }
    let mut uniforms = Vec::new();
    let (of_vertex, of_fragment) = (v.named(Storage::Uniform), f.named(Storage::Uniform));
    for (_, x) in v.globals(Storage::Uniform) {
        let used_in_fragment = of_fragment.get(x.name.as_str()).is_some_and(|y| y.used);
        if x.used || used_in_fragment {
            enumerate(
                v.info,
                &x.name,
                &interface_name(&x.name),
                x.ty,
                &mut uniforms,
            );
        }
    }
    let in_vertex = depth_range(v, &mut uniforms);
    for (_, x) in f.globals(Storage::Uniform) {
        if x.used && !of_vertex.contains_key(x.name.as_str()) {
            enumerate(
                f.info,
                &x.name,
                &interface_name(&x.name),
                x.ty,
                &mut uniforms,
            );
        }
    }
    if !in_vertex {
        depth_range(f, &mut uniforms);
    }
    let mut outputs: Vec<ActiveOutput> = f
        .globals(Storage::Out)
        .filter(|(_, x)| x.used)
        .map(|(_, x)| ActiveOutput {
            name: x.name.clone(),
            ty: gl_type(Type {
                array: None,
                ..x.ty
            }),
            location: x.location.unwrap_or(0),
            size: x.ty.array,
        })
        .collect();
    outputs.extend(essl1_outputs(f));
    let blocks = super::blocks::reflect(v, f, &mut uniforms);
    let block_names = blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.name.clone(), i))
        .collect();
    let uniform_names: HashMap<String, usize> = uniforms
        .iter()
        .enumerate()
        .map(|(i, u)| (u.name.clone(), i))
        .collect();
    Program {
        attributes,
        uniforms,
        outputs,
        blocks,
        uniform_names,
        block_names,
        ..Program::default()
    }
}

/// The fragment colors of a GLSL ES 1.00 shader that are statically used
/// (ADR 0180 section 5): `gl_FragColor` at location 0, or at every draw
/// buffer of `gl_FragData` when the shader writes them all; `gl_FragData`
/// at the locations of its elements.
fn essl1_outputs(f: Side<'_>) -> Vec<ActiveOutput> {
    let builtin = |name: &str| {
        let mut all = f.info.variables.iter();
        all.find(|x| x.builtin && x.used && x.storage == Storage::Out && x.name == name)
    };
    let data_size = f.info.frag_data_size;
    let output = |x: &Variable, size: Option<u32>| ActiveOutput {
        name: x.name.clone(),
        ty: gl_type(Type {
            array: None,
            ..x.ty
        }),
        location: 0,
        size,
    };
    let color = builtin("gl_FragColor").map(|x| {
        let all = f.info.broadcast && data_size > 1;
        output(x, all.then_some(data_size))
    });
    let data = builtin("gl_FragData").map(|x| output(x, Some(data_size)));
    color.into_iter().chain(data).collect()
}

/// The entries of `gl_DepthRange`, all three members, if the shader uses it
/// (OpenGL ES 3.0.6 §2.12.6 lists built-in uniforms; they have no location).
/// True if it does.
fn depth_range(side: Side<'_>, out: &mut Vec<ActiveUniform>) -> bool {
    let range = |t: Type| matches!(t.base, Base::Struct(id) if id == BUILTIN_DEPTH_RANGE);
    let used = side
        .info
        .variables
        .iter()
        .any(|x| x.builtin && x.used && x.storage == Storage::Uniform && range(x.ty));
    if used {
        out.extend(DEPTH_RANGE_MEMBERS.iter().map(|member| ActiveUniform {
            name: format!("gl_DepthRange.{member}"),
            ty: gl_type(Type::of(Base::Num {
                scalar: Scalar::Float,
                cols: 1,
                rows: 1,
            })),
            size: 1,
            emitted: String::new(),
            array: false,
            block: None,
        }));
    }
    used
}

/// The entries of a uniform of type `ty` named `name` (emitted `emitted`).
/// Struct nesting is at most 4 levels, so the recursion is bounded; the
/// number of entries is bounded by the counting of the link (only active
/// uniforms are listed, and they fit the uniform vectors and the texture
/// units).
fn enumerate(info: &Info, name: &str, emitted: &str, ty: Type, out: &mut Vec<ActiveUniform>) {
    match ty.base {
        Base::Struct(id) => {
            let Some(st) = info.struct_type(id) else {
                return;
            };
            let elements: Vec<(String, String)> = match ty.array {
                Some(n) => (0..n)
                    .map(|i| (format!("{name}[{i}]"), format!("{emitted}[{i}]")))
                    .collect(),
                None => vec![(name.to_owned(), emitted.to_owned())],
            };
            for (n, e) in elements {
                for m in &st.members {
                    enumerate(
                        info,
                        &format!("{n}.{}", m.name),
                        &format!("{e}.{}", interface_name(&m.name)),
                        m.ty,
                        out,
                    );
                }
            }
        }
        Base::Num { .. } | Base::Sampler(_) => out.push(ActiveUniform {
            name: if ty.array.is_some() {
                format!("{name}[0]")
            } else {
                name.to_owned()
            },
            ty: gl_type(ty),
            size: ty.array.unwrap_or(1),
            emitted: emitted.to_owned(),
            array: ty.array.is_some(),
            block: None,
        }),
        Base::Void | Base::Block(_) => {}
    }
}
