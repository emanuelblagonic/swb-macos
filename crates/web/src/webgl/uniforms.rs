//! The `uniform*` and `uniformMatrix*` calls and `getUniform` (WebGL 1
//! §5.14.10, WebGL 2 §5.14.10, OpenGL ES 3.0.6 §2.12.6): the location must
//! be of the program in use and of its last link, the form must fit the
//! uniform's type, the data must hold whole values, and only an array
//! takes more than one value. The values go to a shadow per program
//! (`getUniform`, and the texture units of the samplers for the draws) and
//! to a `Uniform` record whose location is the uniform element's place in
//! the GPU process's list (ADR 0060 section 3).

use swb_gpu_ipc::{Command, ErrorCode, TextureTarget, UniformValues};

use super::context::{Context, ObjectRef, Param};
use super::limits::MAX_COMBINED_TEXTURE_IMAGE_UNITS;
use super::programs::{Location, components};

/// The values of a `uniform*` call (the bindings convert the lists, with
/// `srcOffset` and `srcLength`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum UniformData {
    Float(Vec<f32>),
    Int(Vec<i32>),
    Uint(Vec<u32>),
}

impl UniformData {
    fn len(&self) -> usize {
        match self {
            UniformData::Float(v) => v.len(),
            UniformData::Int(v) => v.len(),
            UniformData::Uint(v) => v.len(),
        }
    }
}

/// The shape of a `uniform*` call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    /// `uniform{n}{f,i,ui}[v]`.
    Vector(u8),
    /// `uniformMatrix{columns}x{rows}fv`.
    Matrix {
        columns: u8,
        rows: u8,
        transpose: bool,
    },
}

/// The class of the values of a texture format or a sampler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ValueClass {
    Float,
    Int,
    Uint,
}

/// A sampler type: its texture target, the class of its values and
/// whether it compares depth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SamplerType {
    pub(crate) target: TextureTarget,
    pub(crate) class: ValueClass,
    pub(crate) shadow: bool,
}

/// The sampler of a uniform's GL type, if it is one.
pub(crate) fn sampler(kind: u32) -> Option<SamplerType> {
    use TextureTarget::{CubeMap, Texture2d, Texture2dArray, Texture3d};
    use ValueClass::{Float, Int, Uint};
    let (target, class, shadow) = match kind {
        0x8B5E => (Texture2d, Float, false),      // SAMPLER_2D
        0x8B5F => (Texture3d, Float, false),      // SAMPLER_3D
        0x8B60 => (CubeMap, Float, false),        // SAMPLER_CUBE
        0x8B62 => (Texture2d, Float, true),       // SAMPLER_2D_SHADOW
        0x8DC1 => (Texture2dArray, Float, false), // SAMPLER_2D_ARRAY
        0x8DC4 => (Texture2dArray, Float, true),  // SAMPLER_2D_ARRAY_SHADOW
        0x8DC5 => (CubeMap, Float, true),         // SAMPLER_CUBE_SHADOW
        0x8DCA => (Texture2d, Int, false),        // INT_SAMPLER_2D
        0x8DCB => (Texture3d, Int, false),
        0x8DCC => (CubeMap, Int, false),
        0x8DCF => (Texture2dArray, Int, false),
        0x8DD2 => (Texture2d, Uint, false), // UNSIGNED_INT_SAMPLER_2D
        0x8DD3 => (Texture3d, Uint, false),
        0x8DD4 => (CubeMap, Uint, false),
        0x8DD7 => (Texture2dArray, Uint, false),
        _ => return None,
    };
    Some(SamplerType {
        target,
        class,
        shadow,
    })
}

/// The scalar kind of a uniform's GL type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scalar {
    Float,
    Int,
    Uint,
    Bool,
    Sampler,
}

fn scalar(kind: u32) -> Scalar {
    match kind {
        0x1404 | 0x8B53..=0x8B55 => Scalar::Int,
        0x1405 | 0x8DC6..=0x8DC8 => Scalar::Uint,
        0x8B56..=0x8B59 => Scalar::Bool,
        _ if sampler(kind).is_some() => Scalar::Sampler,
        _ => Scalar::Float,
    }
}

/// The columns and rows of a matrix type.
fn matrix(kind: u32) -> Option<(u8, u8)> {
    Some(match kind {
        0x8B5A => (2, 2),
        0x8B5B => (3, 3),
        0x8B5C => (4, 4),
        0x8B65 => (2, 3),
        0x8B66 => (2, 4),
        0x8B67 => (3, 2),
        0x8B68 => (3, 4),
        0x8B69 => (4, 2),
        0x8B6A => (4, 3),
        _ => return None,
    })
}

/// True for a matrix form with `transpose` true.
fn transposed(form: Form) -> bool {
    matches!(
        form,
        Form::Matrix {
            transpose: true,
            ..
        }
    )
}

/// True if the form and the data's class fit a uniform of GL type `kind`
/// (OpenGL ES 3.0.6 §2.12.6: a bool takes any class; a sampler takes
/// `uniform1i[v]`).
fn fits(kind: u32, form: Form, data: &UniformData) -> bool {
    match form {
        Form::Matrix { columns, rows, .. } => matrix(kind) == Some((columns, rows)),
        Form::Vector(n) => {
            if matrix(kind).is_some() || components(kind) != u32::from(n) {
                return false;
            }
            match (scalar(kind), data) {
                (Scalar::Bool, _)
                | (Scalar::Float, UniformData::Float(_))
                | (Scalar::Int, UniformData::Int(_))
                | (Scalar::Uint, UniformData::Uint(_)) => true,
                (Scalar::Sampler, UniformData::Int(_)) => n == 1,
                _ => false,
            }
        }
    }
}

impl Context {
    /// `uniform*` and `uniformMatrix*`: `data` is `None` when `srcOffset`
    /// or `srcLength` is past the end of the list (WebGL 2 §5.14.10:
    /// `INVALID_VALUE`).
    pub(crate) fn uniform(
        &mut self,
        location: Option<Location>,
        form: Form,
        data: Option<UniformData>,
    ) {
        let total = data.as_ref().map_or(0, UniformData::len);
        self.uniform_list(location, form, data, total);
    }

    /// The most values of a `v` call that the uniform at `location` can
    /// take (the rest of its array); 0 if the call fails at the location,
    /// before it looks at the values.
    pub(crate) fn uniform_cap(&mut self, location: Option<Location>) -> usize {
        let Some(location) = location else { return 0 };
        if !self.live()
            || location.context != self.shared.key
            || self.shadow.programs.current != Some(location.program)
        {
            return 0;
        }
        self.shadow
            .programs
            .programs
            .get(&location.program)
            .and_then(|p| {
                p.linked_program()
                    .filter(|_| p.link_number == location.link)
            })
            .and_then(|l| l.uniforms.get(location.index as usize))
            .map_or(0, |u| {
                components(u.ty) as usize * u.size.saturating_sub(location.element) as usize
            })
    }

    /// [`Context::uniform`] with a list that holds only the values that
    /// the uniform can take (at most [`Context::uniform_cap`]): `total` is
    /// the length of the whole list, for the checks of its length.
    pub(crate) fn uniform_list(
        &mut self,
        location: Option<Location>,
        form: Form,
        data: Option<UniformData>,
        total: usize,
    ) {
        if !self.live() {
            return;
        }
        // A `null` location does nothing (OpenGL ES 3.0.6 §2.12.6: -1).
        let Some(location) = location else { return };
        if location.context != self.shared.key
            || self.shadow.programs.current != Some(location.program)
        {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        let Some(program) = self.shadow.programs.programs.get(&location.program) else {
            self.error(ErrorCode::InvalidOperation);
            return;
        };
        let entry = program
            .linked_program()
            .filter(|_| program.link_number == location.link)
            .and_then(|l| l.uniforms.get(location.index as usize))
            .map(|u| (u.ty, u.size, u.array));
        let Some((kind, size, array)) = entry else {
            self.error(ErrorCode::InvalidOperation);
            return;
        };
        let Some(data) = data else {
            self.error(ErrorCode::InvalidValue);
            return;
        };
        // WebGL 1 §5.14.10: `transpose` must be false.
        if self.webgl1() && transposed(form) {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        if !fits(kind, form, &data) {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        let per_value = components(kind) as usize;
        if total == 0 || !total.is_multiple_of(per_value) {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let count = total / per_value;
        if count > 1 && !array {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        let units = self.limits.int(MAX_COMBINED_TEXTURE_IMAGE_UNITS);
        if let UniformData::Int(values) = &data
            && scalar(kind) == Scalar::Sampler
            && values.iter().any(|&v| v < 0 || i64::from(v) >= units)
        {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        // Values past the end of the array are ignored (OpenGL ES 3.0.6
        // §2.12.6).
        let count = count.min(size.saturating_sub(location.element) as usize);
        let values = column_major(form, data, count * per_value);
        self.store_uniform(location, kind, per_value, &values);
        let Some(first) = self
            .shadow
            .programs
            .programs
            .get(&location.program)
            .and_then(|p| p.first_element.get(location.index as usize))
        else {
            return;
        };
        let record_location = first + location.element;
        let n = match form {
            Form::Vector(n) => n,
            Form::Matrix { .. } => 0,
        };
        let values = match (form, values) {
            (Form::Matrix { columns, rows, .. }, UniformData::Float(values)) => {
                UniformValues::Matrix {
                    columns,
                    rows,
                    values,
                }
            }
            (_, UniformData::Float(values)) => UniformValues::Float {
                components: n,
                values,
            },
            (_, UniformData::Int(values)) => UniformValues::Int {
                components: n,
                values,
            },
            (_, UniformData::Uint(values)) => UniformValues::Uint {
                components: n,
                values,
            },
        };
        self.record(&Command::Uniform {
            location: record_location,
            values,
        });
    }

    /// Writes the values into the program's shadow (bools as 0 and 1).
    fn store_uniform(
        &mut self,
        location: Location,
        kind: u32,
        per_value: usize,
        values: &UniformData,
    ) {
        let Some(slot) = self
            .shadow
            .programs
            .programs
            .get_mut(&location.program)
            .and_then(|p| p.values.get_mut(location.index as usize))
        else {
            return;
        };
        let start = location.element as usize * per_value;
        let bool_kind = scalar(kind) == Scalar::Bool;
        let words: Vec<u32> = match values {
            UniformData::Float(v) => v
                .iter()
                .map(|&x| {
                    if bool_kind {
                        u32::from(x != 0.0)
                    } else {
                        x.to_bits()
                    }
                })
                .collect(),
            UniformData::Int(v) => v
                .iter()
                .map(|&x| {
                    if bool_kind {
                        u32::from(x != 0)
                    } else {
                        x.cast_unsigned()
                    }
                })
                .collect(),
            UniformData::Uint(v) => v
                .iter()
                .map(|&x| if bool_kind { u32::from(x != 0) } else { x })
                .collect(),
        };
        if let Some(target) = slot.get_mut(start..start + words.len()) {
            target.copy_from_slice(&words);
        }
    }

    /// `getUniform` (WebGL 1 §5.14.10): the value at the location from the
    /// program's shadow, by the uniform's type.
    pub(crate) fn get_uniform(&mut self, program: ObjectRef, location: Location) -> Param {
        if !self.live() {
            return Param::Null;
        }
        let Some(id) = self.program_arg(program) else {
            return Param::Null;
        };
        if location.context != self.shared.key || location.program != id {
            self.error(ErrorCode::InvalidOperation);
            return Param::Null;
        }
        let Some(state) = self.shadow.programs.programs.get(&id) else {
            return Param::Null;
        };
        let entry = state
            .linked_program()
            .filter(|_| state.link_number == location.link)
            .and_then(|l| l.uniforms.get(location.index as usize))
            .map(|u| u.ty)
            .zip(state.values.get(location.index as usize));
        let Some((kind, values)) = entry else {
            self.error(ErrorCode::InvalidOperation);
            return Param::Null;
        };
        let n = components(kind) as usize;
        let start = location.element as usize * n;
        let Some(words) = values.get(start..start + n) else {
            return Param::Null;
        };
        let single = n == 1;
        match scalar(kind) {
            Scalar::Float if single => Param::Float(f64::from(f32::from_bits(words[0]))),
            Scalar::Float => {
                Param::Float32Array(words.iter().map(|&w| f32::from_bits(w)).collect())
            }
            Scalar::Int | Scalar::Sampler if single => {
                Param::Int(i64::from(words[0].cast_signed()))
            }
            Scalar::Int | Scalar::Sampler => {
                Param::Int32Array(words.iter().map(|&w| w.cast_signed()).collect())
            }
            Scalar::Uint if single => Param::Int(i64::from(words[0])),
            Scalar::Uint => Param::Uint32Array(words.to_vec()),
            Scalar::Bool if single => Param::Bool(words[0] != 0),
            Scalar::Bool => Param::Bools(words.iter().map(|&w| w != 0).collect()),
        }
    }

    /// The texture unit of each element of the active samplers of the
    /// program `id`, with the sampler's type.
    pub(super) fn sampler_units(&self, id: u32) -> Vec<(u32, SamplerType)> {
        let Some(state) = self.shadow.programs.programs.get(&id) else {
            return Vec::new();
        };
        let Some(link) = state.linked_program() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (u, values) in link.uniforms.iter().zip(&state.values) {
            if let Some(kind) = sampler(u.ty) {
                out.extend(values.iter().map(|&unit| (unit, kind)));
            }
        }
        out
    }
}

/// The first `len` values in the column-major order of the protocol: a
/// matrix with `transpose` comes row after row.
fn column_major(form: Form, data: UniformData, len: usize) -> UniformData {
    match (form, data) {
        (
            Form::Matrix {
                columns,
                rows,
                transpose: true,
            },
            UniformData::Float(values),
        ) => {
            let (c, r) = (usize::from(columns), usize::from(rows));
            let mut out = Vec::with_capacity(len);
            for m in values[..len].chunks_exact(c * r) {
                for col in 0..c {
                    for row in 0..r {
                        out.push(m[row * c + col]);
                    }
                }
            }
            UniformData::Float(out)
        }
        (_, UniformData::Float(mut v)) => {
            v.truncate(len);
            UniformData::Float(v)
        }
        (_, UniformData::Int(mut v)) => {
            v.truncate(len);
            UniformData::Int(v)
        }
        (_, UniformData::Uint(mut v)) => {
            v.truncate(len);
            UniformData::Uint(v)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transposed_matrices_become_column_major() {
        let form = Form::Matrix {
            columns: 3,
            rows: 2,
            transpose: true,
        };
        // Rows (1 2 3) and (4 5 6).
        let data = UniformData::Float(vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        assert_eq!(
            column_major(form, data, 6),
            UniformData::Float(vec![1.0, 4.0, 2.0, 5.0, 3.0, 6.0])
        );
    }

    #[test]
    fn forms_and_types() {
        let f = UniformData::Float(vec![0.0]);
        let i = UniformData::Int(vec![0]);
        let u = UniformData::Uint(vec![0]);
        assert!(fits(0x1406, Form::Vector(1), &f)); // FLOAT
        assert!(!fits(0x1406, Form::Vector(1), &i));
        assert!(fits(0x8B56, Form::Vector(1), &i)); // BOOL
        assert!(fits(0x8B56, Form::Vector(1), &u));
        assert!(fits(0x8B5E, Form::Vector(1), &i)); // SAMPLER_2D
        assert!(!fits(0x8B5E, Form::Vector(1), &f));
        assert!(fits(0x8DC6, Form::Vector(2), &u)); // UNSIGNED_INT_VEC2
        assert!(!fits(0x8B5A, Form::Vector(4), &f)); // FLOAT_MAT2
        let mat = |columns, rows| Form::Matrix {
            columns,
            rows,
            transpose: false,
        };
        assert!(fits(0x8B5A, mat(2, 2), &f));
        assert!(fits(0x8B67, mat(3, 2), &f)); // FLOAT_MAT3x2
        assert!(!fits(0x8B67, mat(2, 3), &f));
    }
}
