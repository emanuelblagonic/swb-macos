//! Facts about the struct types of a shader that the link and the emitter
//! ask for at each use of a type: the std140 layout of a value (for both
//! matrix packings), the cells that it takes in the grid of GLSL ES 3.00
//! chapter 11, and its samplers.
//!
//! A struct of `k` members whose type is a struct of `k` members, 4 levels
//! deep (the limit of WebGL 1 §6.22), has `k`<sup>4</sup> leaves from a
//! source of about 4 `k` declarations: 200 members give 1,600,000,000
//! leaves from 7 KB. A walk over the members of a value at each use takes
//! hours for such a shader. So the facts of each struct type are computed
//! once, from the facts of the types of its members, when the first caller
//! asks for them ([`Info::facts`]): that work is linear in the
//! declarations, and an answer is one look into a table.
//!
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>,
//! <https://registry.khronos.org/webgl/specs/latest/1.0/#6.22>

use std::sync::OnceLock;

use super::pack;
use super::std140::{self, Layout};
use crate::tree::StructId;
use crate::types::{BUILTIN_DEPTH_RANGE, Base, Info, StructMember, Type};

/// The facts of one struct type.
#[derive(Clone, Copy, Debug)]
struct StructFacts {
    /// The std140 layout of a value: with its matrices by columns, and by
    /// rows.
    layout: [Layout; 2],
    /// The cells of the grid of GLSL §11 that the numbers of a value take.
    cells: u64,
    /// The samplers in a value.
    samplers: u64,
}

/// A struct without members: the facts of an id that the shader does not
/// have.
const EMPTY: StructFacts = StructFacts {
    layout: [std140::EMPTY_STRUCT; 2],
    cells: 0,
    samplers: 0,
};

/// The facts of every struct type of a shader, by struct id. The sizes are
/// 64-bit and saturate.
#[derive(Clone, Debug, Default)]
pub(crate) struct Facts {
    structs: Vec<StructFacts>,
}

impl Facts {
    fn of(info: &Info) -> Self {
        let count = info.structs.len();
        let mut facts = Self {
            structs: vec![EMPTY; count],
        };
        let mut done = vec![false; count];
        for k in 0..count {
            facts.fill(info, k, &mut done);
        }
        facts
    }

    /// Computes the struct type `k`, after the struct types of its
    /// members. A member names a type that is complete (GLSL ES 3.00
    /// §4.1.8), so the types make no cycle; `done` ends one all the same.
    /// The depth of the recursion is the nesting of the structs, which the
    /// checks limit (`Limits::struct_nesting`).
    fn fill(&mut self, info: &Info, k: usize, done: &mut [bool]) {
        let (Some(s), Some(flag)) = (info.structs.get(k), done.get_mut(k)) else {
            return;
        };
        if std::mem::replace(flag, true) {
            return;
        }
        for m in &s.members {
            if let Base::Struct(id) = m.ty.base {
                self.fill(info, id.index(), done);
            }
        }
        let computed = self.of_members(&s.members);
        if let Some(slot) = self.structs.get_mut(k) {
            *slot = computed;
        }
    }

    /// The facts of a struct with these members, whose struct types are in
    /// the table.
    fn of_members(&self, members: &[StructMember]) -> StructFacts {
        let layout = [false, true].map(|row_major| {
            std140::of_members(members.iter().map(|m| std140::value(self, m.ty, row_major)))
        });
        let sum = |one: &dyn Fn(Type) -> u64| {
            members
                .iter()
                .fold(0u64, |n, m| n.saturating_add(one(m.ty)))
        };
        StructFacts {
            layout,
            cells: sum(&|ty| self.cells(ty)),
            samplers: sum(&|ty| self.samplers(ty)),
        }
    }

    fn get(&self, id: StructId) -> StructFacts {
        self.structs.get(id.index()).copied().unwrap_or(EMPTY)
    }

    /// The std140 layout of one value of a struct type (rule 9 of
    /// `std140.rs`).
    pub(crate) fn layout(&self, id: StructId, row_major: bool) -> Layout {
        self.get(id).layout[usize::from(row_major)]
    }

    /// The cells of the grid of GLSL §11 that the items of a value of `ty`
    /// take ([`pack::Item::cells`]): a grid with fewer cells cannot hold
    /// them. A sampler takes none.
    pub(crate) fn cells(&self, ty: Type) -> u64 {
        let one = match ty.base {
            Base::Num { cols, rows, .. } => pack::item(cols, rows, 1, false, 0).cells(),
            // `gl_DepthRange`: three floats.
            Base::Struct(id) if id == BUILTIN_DEPTH_RANGE => 3,
            Base::Struct(id) => self.get(id).cells,
            Base::Void | Base::Sampler(_) | Base::Block(_) => 0,
        };
        one.saturating_mul(u64::from(ty.array.unwrap_or(1)))
    }

    /// The samplers in a value of `ty`.
    pub(crate) fn samplers(&self, ty: Type) -> u64 {
        let one = match ty.base {
            Base::Sampler(_) => 1,
            Base::Struct(id) => self.get(id).samplers,
            Base::Void | Base::Num { .. } | Base::Block(_) => 0,
        };
        one.saturating_mul(u64::from(ty.array.unwrap_or(1)))
    }
}

/// The place of the facts in the results of the checks: empty until the
/// first question. Two results are equal with or without the facts.
#[derive(Clone, Debug, Default)]
pub(crate) struct FactsCache(OnceLock<Facts>);

impl PartialEq for FactsCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Info {
    /// The facts of the struct types of the shader, computed at the first
    /// call.
    pub(crate) fn facts(&self) -> &Facts {
        self.facts.0.get_or_init(|| Facts::of(self))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::BasicType as T;
    use crate::types::StructType;

    fn member(ty: Type) -> StructMember {
        StructMember {
            name: "m".to_owned(),
            ty,
            precision: None,
        }
    }

    fn structure(members: Vec<Type>) -> StructType {
        StructType {
            name: None,
            members: members.into_iter().map(member).collect(),
        }
    }

    fn of_struct(k: u32) -> Type {
        Type::of(Base::Struct(StructId(k)))
    }

    fn array(ty: Type, n: u32) -> Type {
        Type {
            array: Some(n),
            ..ty
        }
    }

    #[test]
    fn a_struct_of_structs() {
        // struct A { float; mat2; sampler2D[3]; }; struct B { A[2]; vec3; A; }
        let a = structure(vec![
            Type::FLOAT,
            Type::basic(T::Mat2),
            array(Type::basic(T::Sampler2D), 3),
        ]);
        let b = structure(vec![
            array(of_struct(0), 2),
            Type::basic(T::Vec3),
            of_struct(0),
        ]);
        let info = Info {
            structs: vec![a, b],
            ..Info::default()
        };
        let facts = info.facts();
        // A: the float in one cell, the mat2 in two rows of four.
        assert_eq!(facts.cells(of_struct(0)), 9);
        assert_eq!(facts.samplers(of_struct(0)), 3);
        assert_eq!(facts.cells(of_struct(1)), 3 * 9 + 3);
        assert_eq!(facts.samplers(array(of_struct(1), 5)), 45);
        // A: the float at 0, the columns of the mat2 at 16 and 32.
        assert_eq!(
            facts.layout(StructId(0), false),
            Layout {
                align: 16,
                size: 48
            }
        );
        // B: A[2] at 0, the vec3 at 96, A at 112.
        assert_eq!(facts.layout(StructId(1), true).size, 160);
        // An id that the shader does not have.
        assert_eq!(facts.cells(of_struct(7)), 0);
        assert_eq!(facts.layout(StructId(7), false).size, 0);
        assert_eq!(facts.cells(array(of_struct(BUILTIN_DEPTH_RANGE.0), 2)), 6);
    }

    #[test]
    fn a_table_that_is_not_in_order_or_has_a_cycle() {
        // The struct of the member comes after the struct that names it.
        let info = Info {
            structs: vec![
                structure(vec![of_struct(1), Type::FLOAT]),
                structure(vec![Type::basic(T::Vec4)]),
            ],
            ..Info::default()
        };
        assert_eq!(info.facts().cells(of_struct(0)), 5);
        assert_eq!(info.facts().layout(StructId(0), false).size, 32);
        // No shader has such types; the walk ends.
        let info = Info {
            structs: vec![
                structure(vec![of_struct(1), Type::FLOAT]),
                structure(vec![of_struct(0), Type::FLOAT]),
            ],
            ..Info::default()
        };
        assert_eq!(info.facts().cells(of_struct(1)), 1);
        assert_eq!(info.facts().cells(of_struct(0)), 2);
    }

    #[test]
    fn sizes_saturate() {
        // 4 levels of [65536] of a mat4.
        let big = |ty| structure(vec![array(ty, 65_536)]);
        let info = Info {
            structs: vec![
                big(Type::basic(T::Mat4)),
                big(of_struct(0)),
                big(of_struct(1)),
                big(of_struct(2)),
            ],
            ..Info::default()
        };
        let all = array(of_struct(3), 65_536);
        assert_eq!(info.facts().cells(all), u64::MAX);
        assert_eq!(std140::value(info.facts(), all, false).size, u64::MAX);
        assert_eq!(info.facts().samplers(all), 0);
    }
}
