//! Uniform blocks at link (GLSL ES 3.00 §4.3.7; OpenGL ES 3.0.6 §2.12.6):
//! the blocks that both stages declare must match, the names of members
//! without an instance name must not be ambiguous, the blocks fit the
//! limits, and the reflection lists the blocks and their members.
//!
//! The rules and the sentences are Chromium's (probe cases
//! `uniform-block-link` and `uniform-block-link-order` of
//! `tools/probes/webgl-shaders.json`):
//!
//! - Two blocks of one name match when they have the same number of
//!   members, the same array size, both or neither an instance name (the
//!   instance names may differ), the same matrix packing, and member by
//!   member the same name, type, array size, precision and, for matrices
//!   and structs, matrix packing. A block that a stage does not use is
//!   checked too.
//! - Every block is active, used or not, with all its members (the layout
//!   is std140 always).
//! - The blocks are listed for the vertex shader first, then those that
//!   only the fragment shader declares; for each stage the blocks that are
//!   not arrays in declaration order, then the elements of the arrays.
//! - The uniforms of the blocks come after the uniforms of the default
//!   block, block by block in the order of the list. A member is named
//!   `member` in a block without an instance name and `Block.member` in a
//!   block with one, also in an array of blocks.

use std::collections::{HashMap, HashSet};

use super::facts::Facts;
use super::reflect::{ActiveUniform, BlockUniform};
use super::{Same, Side, gl_type, std140};
use crate::emit::block_name;
use crate::limits::Limits;
use crate::types::{Base, BlockMember, BlockType, Info, Storage, Type};

/// An active uniform block: one entry for a block, one for each element of
/// an array of blocks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveBlock {
    /// The page's name: `Block`, or `Block[i]` for an element of an array.
    pub name: String,
    /// The name in the emitted text, for the driver's
    /// `glGetUniformBlockIndex`.
    pub emitted: String,
    /// `UNIFORM_BLOCK_DATA_SIZE`: the bytes that a buffer range must have
    /// for a draw.
    pub size: u32,
    /// The indices of the block's active uniforms.
    pub uniforms: Vec<u32>,
    /// The vertex shader uses the block statically.
    pub vertex: bool,
    /// The fragment shader uses the block statically.
    pub fragment: bool,
}

const BETWEEN: &str = "differ between VERTEX and FRAGMENT shaders.";

/// A value of a block in one shader, for the comparison.
#[derive(Clone, Copy)]
struct Value<'a> {
    info: &'a Info,
    ty: Type,
    precision: Option<crate::tree::Precision>,
}

/// The first difference of a member of two blocks named `block`; `path` is
/// `Block.member` and then the fields. Struct nesting is at most 4 levels,
/// so the recursion is bounded; `same` has the pairs of struct types
/// without a difference, and each pair is compared once.
fn value_mismatch(
    a: Value<'_>,
    b: Value<'_>,
    block: &str,
    path: &str,
    same: &mut Same,
) -> Option<String> {
    let line = |kind: &str| {
        Some(format!(
            "{kind} of uniform block '{block}' member '{path}' {BETWEEN}"
        ))
    };
    let structs = matches!((a.ty.base, b.ty.base), (Base::Struct(_), Base::Struct(_)));
    if a.ty.base != b.ty.base && !structs {
        return line("Types");
    }
    match (a.ty.array, b.ty.array) {
        (Some(x), Some(y)) if x != y => return line("Array sizes"),
        // Chromium's spelling.
        (Some(_), None) | (None, Some(_)) => return line("Array-nesss"),
        _ => {}
    }
    match (a.ty.base, b.ty.base) {
        (Base::Struct(x), Base::Struct(y)) if same.contains(&(x, y)) => None,
        (Base::Struct(x), Base::Struct(y)) => {
            let (Some(sa), Some(sb)) = (a.info.struct_type(x), b.info.struct_type(y)) else {
                return line("Types");
            };
            if sa.name != sb.name {
                return line("Structure names");
            }
            if sa.members.len() != sb.members.len() {
                return line("Field numbers");
            }
            for (m, n) in sa.members.iter().zip(&sb.members) {
                if m.name != n.name {
                    return line("Field names");
                }
                let (x, y) = (
                    Value {
                        info: a.info,
                        ty: m.ty,
                        precision: m.precision,
                    },
                    Value {
                        info: b.info,
                        ty: n.ty,
                        precision: n.precision,
                    },
                );
                let found = value_mismatch(x, y, block, &format!("{path}.{}", m.name), same);
                if found.is_some() {
                    return found;
                }
            }
            same.insert((x, y));
            None
        }
        _ if a.precision != b.precision => line("Precisions"),
        _ => None,
    }
}

/// The matrix packing concerns a member that is a matrix or a struct.
fn packed(m: &BlockMember) -> bool {
    matches!(m.ty.base, Base::Struct(_) | Base::Num { cols: 2.., .. })
}

/// The value of a member of a block of `side`.
fn member_value<'a>(side: Side<'a>, member: &BlockMember) -> Value<'a> {
    Value {
        info: side.info,
        ty: member.ty,
        precision: member.precision,
    }
}

/// The first difference of two blocks of one name: `vertex` and `fragment`
/// are the stages with their declarations of the block.
fn block_mismatch(
    vertex: (Side<'_>, &BlockType),
    fragment: (Side<'_>, &BlockType),
    same: &mut Same,
) -> Option<String> {
    let ((vertex_side, ours), (fragment_side, theirs)) = (vertex, fragment);
    let name = &ours.name;
    let line = |kind: &str| Some(format!("{kind} of uniform block '{name}' {BETWEEN}"));
    if ours.members.len() != theirs.members.len() {
        return line("Field numbers");
    }
    if ours.array != theirs.array {
        return line("Array sizes");
    }
    if ours.instance.is_some() != theirs.instance.is_some() {
        return line("Instance name qualifiers");
    }
    if ours.row_major != theirs.row_major {
        return line("Matrix Packings");
    }
    for (m, n) in ours.members.iter().zip(&theirs.members) {
        if m.name != n.name {
            return line("Field names");
        }
        let path = format!("{name}.{}", m.name);
        let found = value_mismatch(
            member_value(vertex_side, m),
            member_value(fragment_side, n),
            name,
            &path,
            same,
        );
        if found.is_some() {
            return found;
        }
        if packed(m) && m.row_major != n.row_major {
            return Some(format!(
                "Matrix Packings of uniform block '{name}' member '{path}' {BETWEEN}"
            ));
        }
    }
    None
}

/// The members of the blocks without an instance name of a shader, by
/// name, with the name of their block.
fn free_members(side: Side<'_>) -> HashMap<&str, &str> {
    side.info
        .blocks
        .iter()
        .filter(|b| b.instance.is_none())
        .flat_map(|b| b.members.iter().map(|m| (m.name.as_str(), b.name.as_str())))
        .collect()
}

/// The blocks of both stages match, and no name of a member without an
/// instance name means two things in the program.
///
/// The work is linear in the declarations of both shaders: the blocks of
/// the fragment shader are found by name in a map (this check runs before
/// the count of the blocks, on as many blocks as the sources declare).
pub(super) fn check_blocks(v: Side<'_>, f: Side<'_>) -> Result<(), Vec<String>> {
    // The first block of a name, as a search in declaration order finds.
    let blocks = f.info.blocks.iter().rev();
    let theirs: HashMap<&str, &BlockType> = blocks.map(|b| (b.name.as_str(), b)).collect();
    let mut same = Same::new();
    for a in &v.info.blocks {
        let other = theirs.get(a.name.as_str());
        if let Some(line) = other.and_then(|b| block_mismatch((v, a), (f, b), &mut same)) {
            return Err(vec![line]);
        }
    }
    let (vm, fm) = (free_members(v), free_members(f));
    for (side, members) in [(v, &fm), (f, &vm)] {
        for (_, x) in side.globals(Storage::Uniform) {
            if members.contains_key(x.name.as_str()) {
                return Err(vec![format!(
                    "Name conflicts between a uniform and a uniform block field: {}",
                    x.name
                )]);
            }
        }
    }
    // In the order of the vertex shader's declarations.
    for b in v.info.blocks.iter().filter(|b| b.instance.is_none()) {
        for m in &b.members {
            if let Some(other) = fm.get(m.name.as_str()).filter(|o| **o != b.name) {
                // Chromium names the stages the other way round.
                return Err(vec![format!(
                    "Ambiguous field '{}' in blocks '{other}' (VERTEX shader) and '{}' (FRAGMENT shader) which don't have instance names.",
                    m.name, b.name
                )]);
            }
        }
    }
    Ok(())
}

/// The data size of a block: the end of its last member.
fn data_size(info: &Info, b: &BlockType) -> u64 {
    let facts = info.facts();
    b.members.iter().fold(0, |end, m| {
        let l = std140::value(facts, m.ty, m.row_major);
        std140::round_up(end, l.align).saturating_add(l.size)
    })
}

/// The entries that a block takes in the list of blocks.
fn entries(b: &BlockType) -> u64 {
    u64::from(b.array.unwrap_or(1))
}

/// The blocks fit `MAX_VERTEX_UNIFORM_BLOCKS`, `MAX_FRAGMENT_UNIFORM_BLOCKS`
/// and `MAX_COMBINED_UNIFORM_BLOCKS` (each element of an array counts, used
/// or not), and each block `MAX_UNIFORM_BLOCK_SIZE`.
pub(super) fn count_blocks(v: Side<'_>, f: Side<'_>, limits: &Limits) -> Result<(), Vec<String>> {
    let sides = [
        (v, "VERTEX", limits.max_vertex_uniform_blocks),
        (f, "FRAGMENT", limits.max_fragment_uniform_blocks),
    ];
    for (side, stage, limit) in sides {
        let count = side
            .info
            .blocks
            .iter()
            .fold(0u64, |n, b| n.saturating_add(entries(b)));
        if count > u64::from(limit) {
            return Err(vec![format!(
                "{stage} shader uniform block count exceeds GL_MAX_{stage}_UNIFORM_BUFFERS ({limit})"
            )]);
        }
    }
    let combined = v
        .info
        .blocks
        .iter()
        .chain(only_fragment(v, f))
        .fold(0u64, |n, b| n.saturating_add(entries(b)));
    let limit = limits.max_combined_uniform_blocks;
    if combined > u64::from(limit) {
        // Chromium's limits do not allow this case; the sentence is swb's.
        return Err(vec![format!(
            "uniform block count exceeds GL_MAX_COMBINED_UNIFORM_BLOCKS ({limit})"
        )]);
    }
    let limit = limits.max_uniform_block_size;
    for (side, stage, _) in sides {
        for b in &side.info.blocks {
            if data_size(side.info, b) > u64::from(limit) {
                return Err(vec![format!(
                    "Size of uniform block {} in {stage} shader exceeds GL_MAX_UNIFORM_BLOCK_SIZE ({limit})",
                    b.name
                )]);
            }
        }
    }
    Ok(())
}

/// The blocks that only the fragment shader declares.
fn only_fragment<'a>(v: Side<'a>, f: Side<'a>) -> impl Iterator<Item = &'a BlockType> {
    let vertex: HashSet<&str> = v.info.blocks.iter().map(|b| b.name.as_str()).collect();
    let blocks = f.info.blocks.iter();
    blocks.filter(move |b| !vertex.contains(b.name.as_str()))
}

/// The blocks of a stage in the order of the list: those that are not
/// arrays, then the arrays.
fn listed<'a>(blocks: impl Iterator<Item = &'a BlockType>) -> Vec<&'a BlockType> {
    let (single, arrays): (Vec<_>, Vec<_>) = blocks.partition(|b| b.array.is_none());
    single.into_iter().chain(arrays).collect()
}

/// Adds the blocks of the program and their uniforms to the reflection
/// (the uniforms of the default block are in `uniforms` already). The
/// limits were checked, so the sizes and the counts are small.
pub(super) fn reflect(
    v: Side<'_>,
    f: Side<'_>,
    uniforms: &mut Vec<ActiveUniform>,
) -> Vec<ActiveBlock> {
    let mut blocks = Vec::new();
    let vertex = listed(v.info.blocks.iter()).into_iter().map(|b| (v, b));
    let fragment = listed(only_fragment(v, f)).into_iter().map(|b| (f, b));
    for (side, b) in vertex.chain(fragment) {
        let first = u32::try_from(blocks.len()).unwrap_or(u32::MAX);
        let start = uniforms.len();
        let prefix = match &b.instance {
            Some(_) => format!("{}.", b.name),
            None => String::new(),
        };
        let mut end = 0u64;
        for m in &b.members {
            let facts = side.info.facts();
            let l = std140::value(facts, m.ty, m.row_major);
            let offset = std140::round_up(end, l.align);
            end = offset.saturating_add(l.size);
            let walk = Walk {
                info: side.info,
                facts,
                block: first,
                row_major: m.row_major,
            };
            walk.member(&format!("{prefix}{}", m.name), m.ty, offset, uniforms);
        }
        let indices: Vec<u32> = (start..uniforms.len())
            .map(|i| u32::try_from(i).unwrap_or(u32::MAX))
            .collect();
        let used = |s: Side<'_>| {
            s.info
                .blocks
                .iter()
                .any(|x| x.name == b.name && x.used(s.info))
        };
        let entry = |name: String, emitted: String| ActiveBlock {
            name,
            emitted,
            size: u32::try_from(end).unwrap_or(u32::MAX),
            uniforms: indices.clone(),
            vertex: used(v),
            fragment: used(f),
        };
        let emitted = block_name(&b.name);
        match b.array {
            None => blocks.push(entry(b.name.clone(), emitted)),
            Some(n) => {
                for i in 0..n {
                    blocks.push(entry(format!("{}[{i}]", b.name), format!("{emitted}[{i}]")));
                }
            }
        }
    }
    blocks
}

/// The walk over a member of a block for its uniforms. A block that fits
/// `MAX_UNIFORM_BLOCK_SIZE` has at most a quarter of that many uniforms
/// (each takes 4 bytes or more, and a block holds no sampler), so the walk
/// is short after the limits.
#[derive(Clone, Copy)]
struct Walk<'a> {
    info: &'a Info,
    facts: &'a Facts,
    /// The index of the block (of its first element).
    block: u32,
    row_major: bool,
}

impl Walk<'_> {
    /// The uniforms of a value named `name` at `offset`: one for a scalar,
    /// a vector, a matrix or an array of those; for a struct one for each
    /// field, for an array of structs for each field of each element
    /// (OpenGL ES 3.0.6 §2.12.6). Struct nesting is at most 4 levels.
    fn member(self, name: &str, ty: Type, offset: u64, out: &mut Vec<ActiveUniform>) {
        let Base::Struct(id) = ty.base else {
            self.leaf(name, ty, offset, out);
            return;
        };
        let Some(st) = self.info.struct_type(id) else {
            return;
        };
        let stride = std140::array_stride(self.facts, ty, self.row_major);
        for i in 0..ty.array.unwrap_or(1) {
            let element = match ty.array {
                Some(_) => format!("{name}[{i}]"),
                None => name.to_owned(),
            };
            let mut end = offset.saturating_add(stride.saturating_mul(u64::from(i)));
            for m in &st.members {
                let l = std140::value(self.facts, m.ty, self.row_major);
                let at = std140::round_up(end, l.align);
                end = at.saturating_add(l.size);
                self.member(&format!("{element}.{}", m.name), m.ty, at, out);
            }
        }
    }

    fn leaf(self, name: &str, ty: Type, offset: u64, out: &mut Vec<ActiveUniform>) {
        let matrix = matches!(ty.base, Base::Num { cols: 2.., .. });
        let stride = match ty.array {
            Some(_) => std140::array_stride(self.facts, ty, self.row_major),
            None => 0,
        };
        out.push(ActiveUniform {
            name: match ty.array {
                Some(_) => format!("{name}[0]"),
                None => name.to_owned(),
            },
            ty: gl_type(ty),
            size: ty.array.unwrap_or(1),
            emitted: String::new(),
            array: ty.array.is_some(),
            block: Some(BlockUniform {
                block: self.block,
                offset: u32::try_from(offset).unwrap_or(u32::MAX),
                array_stride: u32::try_from(stride).unwrap_or(u32::MAX),
                matrix_stride: std140::matrix_stride(ty),
                row_major: matrix && self.row_major,
            }),
        });
    }
}
