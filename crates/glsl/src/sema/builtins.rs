//! The built-in functions of GLSL ES 3.00 chapter 8 with every overload,
//! the built-in variables and constants of chapter 7, and the folding of
//! the built-in functions in constant expressions (§4.3.3;
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>).
//!
//! The table below is written by hand from the prototypes of §8.1 to §8.9,
//! in the specification's own notation: `genType` stands for `float`,
//! `vec2`, `vec3`, `vec4` (and `genIType`, `genUType`, `genBType` for the
//! other kinds), `vec`, `ivec`, `uvec`, `bvec` for the vectors of 2 to 4
//! components, `mat` for every matrix type, and `g` before a sampler or
//! `vec4` for the float, signed and unsigned forms. All generic names of
//! one prototype take the same size. `[, float bias]` is the optional
//! bias of the texture functions, which a vertex shader may not pass
//! (§8.8). A parameter named `offset` is a texel offset (§8.8, WebGL 2
//! §6.11). The table is expanded once into one overload per concrete
//! signature.

use std::collections::HashMap;
use std::sync::OnceLock;

use super::value::Value;
use crate::Stage;
use crate::limits::Limits;
use crate::pp::Extension;
use crate::token::{Keyword, keyword};
use crate::tree::{BasicType, Precision};
use crate::types::{Base, Scalar, Storage, Type};

/// The prototypes of GLSL ES 3.00 chapter 8, one per line. A return type
/// may carry a fixed precision. Lines that start with `frag ` exist only in
/// fragment shaders (§8.9).
const TABLE: &str = "
# 8.1 Angle and trigonometry functions
genType radians(genType degrees)
genType degrees(genType radians)
genType sin(genType angle)
genType cos(genType angle)
genType tan(genType angle)
genType asin(genType x)
genType acos(genType x)
genType atan(genType y, genType x)
genType atan(genType y_over_x)
genType sinh(genType x)
genType cosh(genType x)
genType tanh(genType x)
genType asinh(genType x)
genType acosh(genType x)
genType atanh(genType x)
# 8.2 Exponential functions
genType pow(genType x, genType y)
genType exp(genType x)
genType log(genType x)
genType exp2(genType x)
genType log2(genType x)
genType sqrt(genType x)
genType inversesqrt(genType x)
# 8.3 Common functions
genType abs(genType x)
genIType abs(genIType x)
genType sign(genType x)
genIType sign(genIType x)
genType floor(genType x)
genType trunc(genType x)
genType round(genType x)
genType roundEven(genType x)
genType ceil(genType x)
genType fract(genType x)
genType mod(genType x, float y)
genType mod(genType x, genType y)
genType modf(genType x, out genType i)
genType min(genType x, genType y)
genType min(genType x, float y)
genIType min(genIType x, genIType y)
genIType min(genIType x, int y)
genUType min(genUType x, genUType y)
genUType min(genUType x, uint y)
genType max(genType x, genType y)
genType max(genType x, float y)
genIType max(genIType x, genIType y)
genIType max(genIType x, int y)
genUType max(genUType x, genUType y)
genUType max(genUType x, uint y)
genType clamp(genType x, genType minVal, genType maxVal)
genType clamp(genType x, float minVal, float maxVal)
genIType clamp(genIType x, genIType minVal, genIType maxVal)
genIType clamp(genIType x, int minVal, int maxVal)
genUType clamp(genUType x, genUType minVal, genUType maxVal)
genUType clamp(genUType x, uint minVal, uint maxVal)
genType mix(genType x, genType y, genType a)
genType mix(genType x, genType y, float a)
genType mix(genType x, genType y, genBType a)
genType step(genType edge, genType x)
genType step(float edge, genType x)
genType smoothstep(genType edge0, genType edge1, genType x)
genType smoothstep(float edge0, float edge1, genType x)
genBType isnan(genType x)
genBType isinf(genType x)
highp genIType floatBitsToInt(genType value)
highp genUType floatBitsToUint(genType value)
highp genType intBitsToFloat(genIType value)
highp genType uintBitsToFloat(genUType value)
# 8.4 Floating-point pack and unpack functions
highp uint packSnorm2x16(vec2 v)
highp vec2 unpackSnorm2x16(uint p)
highp uint packUnorm2x16(vec2 v)
highp vec2 unpackUnorm2x16(uint p)
highp uint packHalf2x16(vec2 v)
mediump vec2 unpackHalf2x16(uint v)
# 8.5 Geometric functions
float length(genType x)
float distance(genType p0, genType p1)
float dot(genType x, genType y)
vec3 cross(vec3 x, vec3 y)
genType normalize(genType x)
genType faceforward(genType N, genType I, genType Nref)
genType reflect(genType I, genType N)
genType refract(genType I, genType N, float eta)
# 8.6 Matrix functions
mat matrixCompMult(mat x, mat y)
mat2 outerProduct(vec2 c, vec2 r)
mat3 outerProduct(vec3 c, vec3 r)
mat4 outerProduct(vec4 c, vec4 r)
mat2x3 outerProduct(vec3 c, vec2 r)
mat3x2 outerProduct(vec2 c, vec3 r)
mat2x4 outerProduct(vec4 c, vec2 r)
mat4x2 outerProduct(vec2 c, vec4 r)
mat3x4 outerProduct(vec4 c, vec3 r)
mat4x3 outerProduct(vec3 c, vec4 r)
mat2 transpose(mat2 m)
mat3 transpose(mat3 m)
mat4 transpose(mat4 m)
mat2x3 transpose(mat3x2 m)
mat3x2 transpose(mat2x3 m)
mat2x4 transpose(mat4x2 m)
mat4x2 transpose(mat2x4 m)
mat3x4 transpose(mat4x3 m)
mat4x3 transpose(mat3x4 m)
float determinant(mat2 m)
float determinant(mat3 m)
float determinant(mat4 m)
mat2 inverse(mat2 m)
mat3 inverse(mat3 m)
mat4 inverse(mat4 m)
# 8.7 Vector relational functions
bvec lessThan(vec x, vec y)
bvec lessThan(ivec x, ivec y)
bvec lessThan(uvec x, uvec y)
bvec lessThanEqual(vec x, vec y)
bvec lessThanEqual(ivec x, ivec y)
bvec lessThanEqual(uvec x, uvec y)
bvec greaterThan(vec x, vec y)
bvec greaterThan(ivec x, ivec y)
bvec greaterThan(uvec x, uvec y)
bvec greaterThanEqual(vec x, vec y)
bvec greaterThanEqual(ivec x, ivec y)
bvec greaterThanEqual(uvec x, uvec y)
bvec equal(vec x, vec y)
bvec equal(ivec x, ivec y)
bvec equal(uvec x, uvec y)
bvec equal(bvec x, bvec y)
bvec notEqual(vec x, vec y)
bvec notEqual(ivec x, ivec y)
bvec notEqual(uvec x, uvec y)
bvec notEqual(bvec x, bvec y)
bool any(bvec x)
bool all(bvec x)
bvec not(bvec x)
# 8.8 Texture lookup functions
highp ivec2 textureSize(gsampler2D sampler, int lod)
highp ivec3 textureSize(gsampler3D sampler, int lod)
highp ivec2 textureSize(gsamplerCube sampler, int lod)
highp ivec2 textureSize(sampler2DShadow sampler, int lod)
highp ivec2 textureSize(samplerCubeShadow sampler, int lod)
highp ivec3 textureSize(gsampler2DArray sampler, int lod)
highp ivec3 textureSize(sampler2DArrayShadow sampler, int lod)
gvec4 texture(gsampler2D sampler, vec2 P [, float bias])
gvec4 texture(gsampler3D sampler, vec3 P [, float bias])
gvec4 texture(gsamplerCube sampler, vec3 P [, float bias])
float texture(sampler2DShadow sampler, vec3 P [, float bias])
float texture(samplerCubeShadow sampler, vec4 P [, float bias])
gvec4 texture(gsampler2DArray sampler, vec3 P [, float bias])
float texture(sampler2DArrayShadow sampler, vec4 P)
gvec4 textureProj(gsampler2D sampler, vec3 P [, float bias])
gvec4 textureProj(gsampler2D sampler, vec4 P [, float bias])
gvec4 textureProj(gsampler3D sampler, vec4 P [, float bias])
float textureProj(sampler2DShadow sampler, vec4 P [, float bias])
gvec4 textureLod(gsampler2D sampler, vec2 P, float lod)
gvec4 textureLod(gsampler3D sampler, vec3 P, float lod)
gvec4 textureLod(gsamplerCube sampler, vec3 P, float lod)
float textureLod(sampler2DShadow sampler, vec3 P, float lod)
gvec4 textureLod(gsampler2DArray sampler, vec3 P, float lod)
gvec4 textureOffset(gsampler2D sampler, vec2 P, ivec2 offset [, float bias])
gvec4 textureOffset(gsampler3D sampler, vec3 P, ivec3 offset [, float bias])
float textureOffset(sampler2DShadow sampler, vec3 P, ivec2 offset [, float bias])
gvec4 textureOffset(gsampler2DArray sampler, vec3 P, ivec2 offset [, float bias])
gvec4 texelFetch(gsampler2D sampler, ivec2 P, int lod)
gvec4 texelFetch(gsampler3D sampler, ivec3 P, int lod)
gvec4 texelFetch(gsampler2DArray sampler, ivec3 P, int lod)
gvec4 texelFetchOffset(gsampler2D sampler, ivec2 P, int lod, ivec2 offset)
gvec4 texelFetchOffset(gsampler3D sampler, ivec3 P, int lod, ivec3 offset)
gvec4 texelFetchOffset(gsampler2DArray sampler, ivec3 P, int lod, ivec2 offset)
gvec4 textureProjOffset(gsampler2D sampler, vec3 P, ivec2 offset [, float bias])
gvec4 textureProjOffset(gsampler2D sampler, vec4 P, ivec2 offset [, float bias])
gvec4 textureProjOffset(gsampler3D sampler, vec4 P, ivec3 offset [, float bias])
float textureProjOffset(sampler2DShadow sampler, vec4 P, ivec2 offset [, float bias])
gvec4 textureLodOffset(gsampler2D sampler, vec2 P, float lod, ivec2 offset)
gvec4 textureLodOffset(gsampler3D sampler, vec3 P, float lod, ivec3 offset)
float textureLodOffset(sampler2DShadow sampler, vec3 P, float lod, ivec2 offset)
gvec4 textureLodOffset(gsampler2DArray sampler, vec3 P, float lod, ivec2 offset)
gvec4 textureProjLod(gsampler2D sampler, vec3 P, float lod)
gvec4 textureProjLod(gsampler2D sampler, vec4 P, float lod)
gvec4 textureProjLod(gsampler3D sampler, vec4 P, float lod)
float textureProjLod(sampler2DShadow sampler, vec4 P, float lod)
gvec4 textureProjLodOffset(gsampler2D sampler, vec3 P, float lod, ivec2 offset)
gvec4 textureProjLodOffset(gsampler2D sampler, vec4 P, float lod, ivec2 offset)
gvec4 textureProjLodOffset(gsampler3D sampler, vec4 P, float lod, ivec3 offset)
float textureProjLodOffset(sampler2DShadow sampler, vec4 P, float lod, ivec2 offset)
gvec4 textureGrad(gsampler2D sampler, vec2 P, vec2 dPdx, vec2 dPdy)
gvec4 textureGrad(gsampler3D sampler, vec3 P, vec3 dPdx, vec3 dPdy)
gvec4 textureGrad(gsamplerCube sampler, vec3 P, vec3 dPdx, vec3 dPdy)
float textureGrad(sampler2DShadow sampler, vec3 P, vec2 dPdx, vec2 dPdy)
float textureGrad(samplerCubeShadow sampler, vec4 P, vec3 dPdx, vec3 dPdy)
gvec4 textureGrad(gsampler2DArray sampler, vec3 P, vec2 dPdx, vec2 dPdy)
float textureGrad(sampler2DArrayShadow sampler, vec4 P, vec2 dPdx, vec2 dPdy)
gvec4 textureGradOffset(gsampler2D sampler, vec2 P, vec2 dPdx, vec2 dPdy, ivec2 offset)
gvec4 textureGradOffset(gsampler3D sampler, vec3 P, vec3 dPdx, vec3 dPdy, ivec3 offset)
float textureGradOffset(sampler2DShadow sampler, vec3 P, vec2 dPdx, vec2 dPdy, ivec2 offset)
gvec4 textureGradOffset(gsampler2DArray sampler, vec3 P, vec2 dPdx, vec2 dPdy, ivec2 offset)
float textureGradOffset(sampler2DArrayShadow sampler, vec4 P, vec2 dPdx, vec2 dPdy, ivec2 offset)
gvec4 textureProjGrad(gsampler2D sampler, vec3 P, vec2 dPdx, vec2 dPdy)
gvec4 textureProjGrad(gsampler2D sampler, vec4 P, vec2 dPdx, vec2 dPdy)
gvec4 textureProjGrad(gsampler3D sampler, vec4 P, vec3 dPdx, vec3 dPdy)
float textureProjGrad(sampler2DShadow sampler, vec4 P, vec2 dPdx, vec2 dPdy)
gvec4 textureProjGradOffset(gsampler2D sampler, vec3 P, vec2 dPdx, vec2 dPdy, ivec2 offset)
gvec4 textureProjGradOffset(gsampler2D sampler, vec4 P, vec2 dPdx, vec2 dPdy, ivec2 offset)
gvec4 textureProjGradOffset(gsampler3D sampler, vec4 P, vec3 dPdx, vec3 dPdy, ivec3 offset)
float textureProjGradOffset(sampler2DShadow sampler, vec4 P, vec2 dPdx, vec2 dPdy, ivec2 offset)
# 8.9 Fragment processing functions
frag genType dFdx(genType p)
frag genType dFdy(genType p)
frag genType fwidth(genType p)
";

/// One concrete overload of a built-in function.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Overload {
    pub(crate) name: &'static str,
    pub(crate) ret: Type,
    /// A precision that §8 fixes for the result.
    pub(crate) ret_precision: Option<Precision>,
    pub(crate) params: Vec<Type>,
    /// The parameters that are `out` (bit i for parameter i).
    pub(crate) out_params: u32,
    /// Only in fragment shaders (§8.8 bias, §8.9).
    pub(crate) fragment_only: bool,
    /// Only in vertex shaders (GLSL ES 1.00 §8.7: the `Lod` functions).
    pub(crate) vertex_only: bool,
    /// GLSL ES 1.00: the extension that has the function.
    pub(crate) extension: Option<Extension>,
    /// The name of the function in GLSL ES 3.00, which the emitter writes
    /// (`texture2D` is `texture`).
    pub(crate) emit: &'static str,
    /// A texture function: not in constant expressions; the precision of
    /// the result is the sampler's (§8).
    pub(crate) texture: bool,
    /// The index of the texel offset parameter.
    pub(crate) offset: Option<usize>,
}

/// The overloads of GLSL ES 3.00 by name.
pub(crate) fn overloads(name: &str) -> &'static [Overload] {
    static TABLE_MAP: OnceLock<HashMap<&'static str, Vec<Overload>>> = OnceLock::new();
    TABLE_MAP
        .get_or_init(|| expand_table(TABLE))
        .get(name)
        .map_or(&[], Vec::as_slice)
}

/// The overloads of GLSL ES 1.00 by name, those of the extensions
/// included.
pub(crate) fn essl1_overloads(name: &str) -> &'static [Overload] {
    static TABLE_MAP: OnceLock<HashMap<&'static str, Vec<Overload>>> = OnceLock::new();
    TABLE_MAP
        .get_or_init(|| expand_table(super::builtins_essl1::TABLE))
        .get(name)
        .map_or(&[], Vec::as_slice)
}

/// Whether `name` is a built-in function.
pub(crate) fn is_builtin_function(name: &str) -> bool {
    !overloads(name).is_empty()
}

/// Every overload, for the tests.
#[cfg(test)]
pub(crate) fn all_overloads() -> Vec<Overload> {
    let mut all: Vec<Overload> = expand_table(TABLE).into_values().flatten().collect();
    all.sort_by(|a, b| a.name.cmp(b.name));
    all
}

/// The sizes and kinds that the generic names of a prototype take.
#[derive(Clone, Copy)]
struct Subst {
    n: u8,
    mat: (u8, u8),
    g: Scalar,
}

/// The generic names that a prototype uses.
#[derive(Default)]
struct Uses {
    gen_type: bool,
    vec: bool,
    mat: bool,
    g: bool,
}

pub(super) fn expand_table(table: &'static str) -> HashMap<&'static str, Vec<Overload>> {
    let mut map: HashMap<&'static str, Vec<Overload>> = HashMap::new();
    for whole in table.lines().map(str::trim) {
        if whole.is_empty() || whole.starts_with('#') {
            continue;
        }
        // `prototype -> name`: the name in GLSL ES 3.00.
        let (line, emit) = match whole.split_once(" -> ") {
            Some((line, emit)) => (line, Some(emit)),
            None => (whole, None),
        };
        let (line, bias) = match line.strip_suffix(" [, float bias])") {
            Some(rest) => (rest, true),
            None => (line.strip_suffix(')').unwrap_or(line), false),
        };
        let mut variants = vec![(line.to_owned(), false)];
        if bias {
            variants.push((format!("{line}, float bias"), true));
        }
        for (text, with_bias) in variants {
            // The text is the table's, with ", float bias" appended: keep
            // the name as a slice of the table.
            for mut o in expand_line(line, &text, with_bias) {
                o.emit = emit.unwrap_or(o.name);
                let list = map.entry(o.name).or_default();
                if !list.iter().any(|x| x.params == o.params) {
                    list.push(o);
                }
            }
        }
    }
    map
}

/// Where a prototype of the table applies.
#[derive(Clone, Copy)]
struct Scope {
    /// The extension of GLSL ES 1.00 that has the function.
    extension: Option<Extension>,
    vertex_only: bool,
    fragment_only: bool,
}

/// Takes the prefixes from a line of the table and from its prototype:
/// `frag ` and `vert ` for the stage, `NAME: ` for the extension of GLSL ES
/// 1.00 (its functions are in fragment shaders only; Chromium, measured).
fn strip_prefixes<'a>(
    mut table_line: &'static str,
    mut text: &'a str,
    bias: bool,
) -> (Scope, &'static str, &'a str) {
    let mut extension = None;
    for e in Extension::ALL {
        let prefix = format!("{}: ", e.name());
        if let Some(rest) = table_line.strip_prefix(prefix.as_str()) {
            extension = Some(e);
            table_line = rest;
            text = text.strip_prefix(prefix.as_str()).unwrap_or(text);
        }
    }
    let vertex_only = table_line.starts_with("vert ");
    if let Some(rest) = table_line.strip_prefix("vert ") {
        table_line = rest;
        text = text.strip_prefix("vert ").unwrap_or(text);
    }
    let mut fragment_only = bias || extension.is_some();
    if let Some(rest) = table_line.strip_prefix("frag ") {
        fragment_only = true;
        table_line = rest;
        text = text.strip_prefix("frag ").unwrap_or(text);
    }
    let scope = Scope {
        extension,
        vertex_only,
        fragment_only,
    };
    (scope, table_line, text)
}

/// The overloads of one prototype: `table_line` is the line of the table
/// (for the name), `text` the prototype without its `)`.
fn expand_line(table_line: &'static str, text: &str, bias: bool) -> Vec<Overload> {
    let (scope, table_line, text) = strip_prefixes(table_line, text, bias);
    let Some((head, params)) = text.split_once('(') else {
        return Vec::new();
    };
    let mut head_words: Vec<&str> = head.split_whitespace().collect();
    let Some(name_text) = head_words.pop() else {
        return Vec::new();
    };
    // The name as a slice of the static table.
    let name = table_line
        .find(&format!(" {name_text}("))
        .map_or("", |i| &table_line[i + 1..i + 1 + name_text.len()]);
    let (ret_precision, ret_word) = match head_words.as_slice() {
        ["highp", t] => (Some(Precision::High), *t),
        ["mediump", t] => (Some(Precision::Medium), *t),
        [t] => (None, *t),
        _ => return Vec::new(),
    };
    let params: Vec<(bool, &str, &str)> = params
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| {
            let words: Vec<&str> = p.split_whitespace().collect();
            match words.as_slice() {
                ["out", t, n] => (true, *t, *n),
                [t, n] => (false, *t, *n),
                [t] => (false, *t, ""),
                _ => (false, "", ""),
            }
        })
        .collect();
    let mut uses = Uses::default();
    for word in std::iter::once(ret_word).chain(params.iter().map(|p| p.1)) {
        match word {
            "genType" | "genIType" | "genUType" | "genBType" => uses.gen_type = true,
            "vec" | "ivec" | "uvec" | "bvec" => uses.vec = true,
            "mat" => uses.mat = true,
            w if w.starts_with('g') && (w.starts_with("gsampler") || w == "gvec4") => uses.g = true,
            _ => {}
        }
    }
    let sizes: Vec<u8> = if uses.gen_type {
        vec![1, 2, 3, 4]
    } else if uses.vec {
        vec![2, 3, 4]
    } else {
        vec![1]
    };
    let mats: Vec<(u8, u8)> = if uses.mat {
        (2..=4).flat_map(|c| (2..=4).map(move |r| (c, r))).collect()
    } else {
        vec![(2, 2)]
    };
    let gs: &[Scalar] = if uses.g {
        &[Scalar::Float, Scalar::Int, Scalar::Uint]
    } else {
        &[Scalar::Float]
    };
    let offset = params.iter().position(|p| p.2 == "offset");
    let out_params = params
        .iter()
        .enumerate()
        .filter(|(_, p)| p.0)
        .fold(0u32, |m, (i, _)| m | (1 << i));
    let texture = name.starts_with("texture") || name.starts_with("texel");
    let mut out = Vec::new();
    for &n in &sizes {
        for &mat in &mats {
            for &g in gs {
                let s = Subst { n, mat, g };
                let Some(ret) = resolve(ret_word, s) else {
                    continue;
                };
                let Some(param_types) = params
                    .iter()
                    .map(|p| resolve(p.1, s))
                    .collect::<Option<Vec<Type>>>()
                else {
                    continue;
                };
                out.push(Overload {
                    name,
                    ret,
                    ret_precision,
                    params: param_types,
                    out_params,
                    fragment_only: scope.fragment_only,
                    vertex_only: scope.vertex_only,
                    extension: scope.extension,
                    emit: name,
                    texture,
                    offset,
                });
            }
        }
    }
    out
}

/// The type of a word of the table under a substitution.
fn resolve(word: &str, s: Subst) -> Option<Type> {
    use BasicType as T;
    let sampler = |f, i, u| {
        Some(Type::basic(match s.g {
            Scalar::Int => i,
            Scalar::Uint => u,
            _ => f,
        }))
    };
    match word {
        "genType" | "vec" => Some(Type::vector(Scalar::Float, s.n)),
        "genIType" | "ivec" => Some(Type::vector(Scalar::Int, s.n)),
        "genUType" | "uvec" => Some(Type::vector(Scalar::Uint, s.n)),
        "genBType" | "bvec" => Some(Type::vector(Scalar::Bool, s.n)),
        "mat" => Some(Type::num(Scalar::Float, s.mat.0, s.mat.1)),
        "gvec4" => Some(Type::vector(s.g, 4)),
        "gsampler2D" => sampler(T::Sampler2D, T::ISampler2D, T::USampler2D),
        "gsampler3D" => sampler(T::Sampler3D, T::ISampler3D, T::USampler3D),
        "gsamplerCube" => sampler(T::SamplerCube, T::ISamplerCube, T::USamplerCube),
        "gsampler2DArray" => sampler(T::Sampler2DArray, T::ISampler2DArray, T::USampler2DArray),
        other => match keyword(other) {
            Some(Keyword::Type(t)) => Some(Type::basic(t)),
            _ => None,
        },
    }
}

// ----- Built-in variables and constants (chapter 7) -----

/// A built-in variable or constant.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BuiltinVar {
    pub(crate) name: &'static str,
    pub(crate) ty: Type,
    pub(crate) precision: Option<Precision>,
    pub(crate) storage: Storage,
    /// The value of a constant of §7.3.
    pub(crate) value: Option<i32>,
}

/// The built-in variable `name` of a stage (§7.1 to §7.4), with the
/// constants of §7.3 from swb's limits.
pub(crate) fn builtin_var(name: &str, stage: Stage, limits: &Limits) -> Option<BuiltinVar> {
    use Precision::{High, Medium};
    let var = |name, ty, precision, storage| {
        Some(BuiltinVar {
            name,
            ty,
            precision,
            storage,
            value: None,
        })
    };
    let float = |n| Type::vector(Scalar::Float, n);
    let vertex = stage == Stage::Vertex;
    match name {
        "gl_VertexID" if vertex => var("gl_VertexID", Type::INT, Some(High), Storage::In),
        "gl_InstanceID" if vertex => var("gl_InstanceID", Type::INT, Some(High), Storage::In),
        "gl_Position" if vertex => var("gl_Position", float(4), Some(High), Storage::Out),
        "gl_PointSize" if vertex => var("gl_PointSize", float(1), Some(High), Storage::Out),
        "gl_FragCoord" if !vertex => var("gl_FragCoord", float(4), Some(High), Storage::In),
        "gl_FrontFacing" if !vertex => var("gl_FrontFacing", Type::BOOL, None, Storage::In),
        "gl_FragDepth" if !vertex => var("gl_FragDepth", float(1), Some(High), Storage::Out),
        "gl_PointCoord" if !vertex => var("gl_PointCoord", float(2), Some(Medium), Storage::In),
        "gl_DepthRange" => var(
            "gl_DepthRange",
            Type::of(Base::Struct(crate::types::BUILTIN_DEPTH_RANGE)),
            None,
            Storage::Uniform,
        ),
        _ => builtin_constant(name, limits).map(|(name, v)| BuiltinVar {
            name,
            ty: Type::INT,
            precision: Some(Medium),
            storage: Storage::Const,
            value: Some(v),
        }),
    }
}

/// The constants of §7.3, with swb's values (ADR 0060 section 6).
#[allow(clippy::cast_possible_wrap)]
/// A built-in variable or constant of GLSL ES 1.00 (§7; the extensions
/// `GL_EXT_frag_depth` and `GL_EXT_draw_buffers`). `frag_data` is the size
/// of `gl_FragData`.
pub(crate) fn essl1_builtin_var(
    name: &str,
    stage: Stage,
    limits: &Limits,
    frag_data: u32,
) -> Option<BuiltinVar> {
    use Precision::{High, Medium};
    let var = |name, ty, precision, storage| {
        Some(BuiltinVar {
            name,
            ty,
            precision,
            storage,
            value: None,
        })
    };
    let float = |n| Type::vector(Scalar::Float, n);
    let vertex = stage == Stage::Vertex;
    let constant = |name, v: u32| {
        Some(BuiltinVar {
            name,
            ty: Type::INT,
            precision: Some(Medium),
            storage: Storage::Const,
            value: Some(i32::try_from(v).unwrap_or(i32::MAX)),
        })
    };
    match name {
        "gl_Position" if vertex => var("gl_Position", float(4), Some(High), Storage::Out),
        "gl_PointSize" if vertex => var("gl_PointSize", float(1), Some(Medium), Storage::Out),
        "gl_FragCoord" if !vertex => var("gl_FragCoord", float(4), Some(Medium), Storage::In),
        "gl_FrontFacing" if !vertex => var("gl_FrontFacing", Type::BOOL, None, Storage::In),
        "gl_PointCoord" if !vertex => var("gl_PointCoord", float(2), Some(Medium), Storage::In),
        "gl_FragColor" if !vertex => var("gl_FragColor", float(4), Some(Medium), Storage::Out),
        "gl_FragData" if !vertex => {
            let ty = Type {
                array: Some(frag_data),
                ..float(4)
            };
            var("gl_FragData", ty, Some(Medium), Storage::Out)
        }
        "gl_FragDepthEXT" if !vertex && limits.webgl1 && limits.extensions.frag_depth => {
            var("gl_FragDepthEXT", float(1), Some(High), Storage::Out)
        }
        "gl_DepthRange" => var(
            "gl_DepthRange",
            Type::of(Base::Struct(crate::types::BUILTIN_DEPTH_RANGE)),
            None,
            Storage::Uniform,
        ),
        "gl_MaxVertexAttribs" => constant("gl_MaxVertexAttribs", limits.max_vertex_attribs),
        "gl_MaxVertexUniformVectors" => constant(
            "gl_MaxVertexUniformVectors",
            limits.max_vertex_uniform_vectors,
        ),
        "gl_MaxVaryingVectors" => constant("gl_MaxVaryingVectors", limits.max_varying_vectors),
        "gl_MaxVertexTextureImageUnits" => constant(
            "gl_MaxVertexTextureImageUnits",
            limits.max_vertex_texture_image_units,
        ),
        "gl_MaxCombinedTextureImageUnits" => constant(
            "gl_MaxCombinedTextureImageUnits",
            limits.max_combined_texture_image_units,
        ),
        "gl_MaxTextureImageUnits" => {
            constant("gl_MaxTextureImageUnits", limits.max_texture_image_units)
        }
        "gl_MaxFragmentUniformVectors" => constant(
            "gl_MaxFragmentUniformVectors",
            limits.max_fragment_uniform_vectors,
        ),
        "gl_MaxDrawBuffers" => constant("gl_MaxDrawBuffers", limits.essl1_max_draw_buffers()),
        _ => None,
    }
}

/// The built-in constant `name` of GLSL ES 3.00 (§7.3) and its value in a
/// context of the limits `l`.
pub(crate) fn builtin_constant(name: &str, l: &Limits) -> Option<(&'static str, i32)> {
    let list: [(&'static str, i64); 11] = [
        ("gl_MaxVertexAttribs", l.max_vertex_attribs.into()),
        (
            "gl_MaxVertexUniformVectors",
            l.max_vertex_uniform_vectors.into(),
        ),
        (
            "gl_MaxVertexOutputVectors",
            (l.max_vertex_output_components / 4).into(),
        ),
        (
            "gl_MaxFragmentInputVectors",
            (l.max_fragment_input_components / 4).into(),
        ),
        (
            "gl_MaxVertexTextureImageUnits",
            l.max_vertex_texture_image_units.into(),
        ),
        (
            "gl_MaxCombinedTextureImageUnits",
            l.max_combined_texture_image_units.into(),
        ),
        ("gl_MaxTextureImageUnits", l.max_texture_image_units.into()),
        (
            "gl_MaxFragmentUniformVectors",
            l.max_fragment_uniform_vectors.into(),
        ),
        ("gl_MaxDrawBuffers", l.max_draw_buffers.into()),
        (
            "gl_MinProgramTexelOffset",
            l.min_program_texel_offset.into(),
        ),
        (
            "gl_MaxProgramTexelOffset",
            l.max_program_texel_offset.into(),
        ),
    ];
    list.iter()
        .find(|(n, _)| *n == name)
        .map(|&(n, v)| (n, i32::try_from(v).unwrap_or(i32::MAX)))
}

/// The members of `gl_DepthRangeParameters` (§7.4): all `highp float`.
pub(crate) const DEPTH_RANGE_MEMBERS: [&str; 3] = ["near", "far", "diff"];

// ----- Folding (§4.3.3) -----

/// Folds a call of a built-in function whose arguments are constants.
/// `None` for the functions that are not constant expressions (texture
/// lookups, `modf` with its output). One arm per function of §8.
#[allow(clippy::too_many_lines)]
pub(crate) fn fold(o: &Overload, args: &[(Type, &[Value])]) -> Option<Vec<Value>> {
    if o.texture || o.out_params != 0 {
        return None;
    }
    let n = component_count(o.ret);
    let fl = |f: &dyn Fn(&[f32]) -> f32| -> Vec<Value> {
        per_component(args, n, |v| Value::Float(f(&floats(v))))
    };
    let arg = |i: usize| args.get(i).map_or(&[][..], |a| a.1);
    Some(match o.name {
        "radians" => fl(&|x| x[0].to_radians()),
        "degrees" => fl(&|x| x[0].to_degrees()),
        "sin" => fl(&|x| x[0].sin()),
        "cos" => fl(&|x| x[0].cos()),
        "tan" => fl(&|x| x[0].tan()),
        "asin" => fl(&|x| x[0].asin()),
        "acos" => fl(&|x| x[0].acos()),
        "atan" if args.len() == 2 => fl(&|x| x[0].atan2(x[1])),
        "atan" => fl(&|x| x[0].atan()),
        "sinh" => fl(&|x| x[0].sinh()),
        "cosh" => fl(&|x| x[0].cosh()),
        "tanh" => fl(&|x| x[0].tanh()),
        "asinh" => fl(&|x| x[0].asinh()),
        "acosh" => fl(&|x| x[0].acosh()),
        "atanh" => fl(&|x| x[0].atanh()),
        "pow" => fl(&|x| x[0].powf(x[1])),
        "exp" => fl(&|x| x[0].exp()),
        "log" => fl(&|x| x[0].ln()),
        "exp2" => fl(&|x| x[0].exp2()),
        "log2" => fl(&|x| x[0].log2()),
        "sqrt" => fl(&|x| x[0].sqrt()),
        "inversesqrt" => fl(&|x| 1.0 / x[0].sqrt()),
        "abs" | "sign" | "min" | "max" | "clamp" => per_component(args, n, |v| numeric(o.name, v)),
        "floor" => fl(&|x| x[0].floor()),
        "trunc" => fl(&|x| x[0].trunc()),
        "round" => fl(&|x| x[0].round()),
        "roundEven" => fl(&|x| x[0].round_ties_even()),
        "ceil" => fl(&|x| x[0].ceil()),
        "fract" => fl(&|x| x[0] - x[0].floor()),
        "mod" => fl(&|x| x[0] - x[1] * (x[0] / x[1]).floor()),
        "mix" => per_component(args, n, |v| {
            if let Some(Value::Bool(b)) = v.get(2) {
                if *b { v[1] } else { v[0] }
            } else {
                let x = floats(v);
                Value::Float(x[0] * (1.0 - x[2]) + x[1] * x[2])
            }
        }),
        "step" => fl(&|x| if x[1] < x[0] { 0.0 } else { 1.0 }),
        "smoothstep" => fl(&|x| {
            let t = ((x[2] - x[0]) / (x[1] - x[0])).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        }),
        "isnan" => per_component(args, n, |v| Value::Bool(v[0].f().is_nan())),
        "isinf" => per_component(args, n, |v| Value::Bool(v[0].f().is_infinite())),
        "floatBitsToInt" => {
            per_component(args, n, |v| Value::Int(v[0].f().to_bits().cast_signed()))
        }
        "floatBitsToUint" => per_component(args, n, |v| Value::Uint(v[0].f().to_bits())),
        "intBitsToFloat" | "uintBitsToFloat" => per_component(args, n, |v| match v[0] {
            Value::Int(i) => Value::Float(f32::from_bits(i.cast_unsigned())),
            Value::Uint(u) => Value::Float(f32::from_bits(u)),
            other => other,
        }),
        "packSnorm2x16" | "packUnorm2x16" | "packHalf2x16" => {
            vec![Value::Uint(pack(o.name, arg(0)))]
        }
        "unpackSnorm2x16" | "unpackUnorm2x16" | "unpackHalf2x16" => unpack(o.name, arg(0)),
        "length" => vec![Value::Float(dot(arg(0), arg(0)).sqrt())],
        "distance" => {
            let d: Vec<f32> = arg(0)
                .iter()
                .zip(arg(1))
                .map(|(a, b)| a.f() - b.f())
                .collect();
            vec![Value::Float(d.iter().map(|x| x * x).sum::<f32>().sqrt())]
        }
        "dot" => vec![Value::Float(dot(arg(0), arg(1)))],
        "cross" => {
            let (a, b) = (floats(arg(0)), floats(arg(1)));
            if a.len() < 3 || b.len() < 3 {
                return None;
            }
            [
                a[1] * b[2] - b[1] * a[2],
                a[2] * b[0] - b[2] * a[0],
                a[0] * b[1] - b[0] * a[1],
            ]
            .map(Value::Float)
            .to_vec()
        }
        "normalize" => {
            let len = dot(arg(0), arg(0)).sqrt();
            arg(0).iter().map(|v| Value::Float(v.f() / len)).collect()
        }
        "faceforward" => {
            let sign = if dot(arg(2), arg(1)) < 0.0 { 1.0 } else { -1.0 };
            arg(0).iter().map(|v| Value::Float(sign * v.f())).collect()
        }
        "reflect" => {
            let d = dot(arg(1), arg(0));
            arg(0)
                .iter()
                .zip(arg(1))
                .map(|(i, nn)| Value::Float(i.f() - 2.0 * d * nn.f()))
                .collect()
        }
        "refract" => {
            let eta = arg(2).first().map_or(0.0, |v| v.f());
            let d = dot(arg(1), arg(0));
            let k = 1.0 - eta * eta * (1.0 - d * d);
            arg(0)
                .iter()
                .zip(arg(1))
                .map(|(i, nn)| {
                    Value::Float(if k < 0.0 {
                        0.0
                    } else {
                        eta * i.f() - (eta * d + k.sqrt()) * nn.f()
                    })
                })
                .collect()
        }
        "matrixCompMult" => arg(0)
            .iter()
            .zip(arg(1))
            .map(|(a, b)| Value::Float(a.f() * b.f()))
            .collect(),
        "outerProduct" => {
            let (c, r) = (floats(arg(0)), floats(arg(1)));
            r.iter()
                .flat_map(|rv| c.iter().map(move |cv| Value::Float(cv * rv)))
                .collect()
        }
        "transpose" => {
            let (_, cols, rows) = args.first()?.0.as_num()?;
            let (cols, rows) = (usize::from(cols), usize::from(rows));
            let m = floats(arg(0));
            (0..rows)
                .flat_map(|c| (0..cols).map(move |r| (c, r)))
                .map(|(c, r)| Value::Float(m.get(r * rows + c).copied().unwrap_or(0.0)))
                .collect()
        }
        "determinant" => vec![Value::Float(determinant(&floats(arg(0))))],
        "inverse" => inverse(&floats(arg(0)))
            .into_iter()
            .map(Value::Float)
            .collect(),
        "lessThan" | "lessThanEqual" | "greaterThan" | "greaterThanEqual" | "equal"
        | "notEqual" => per_component(args, n, |v| Value::Bool(compare(o.name, v[0], v[1]))),
        "any" => vec![Value::Bool(arg(0).iter().any(|v| v.truth()))],
        "all" => vec![Value::Bool(arg(0).iter().all(|v| v.truth()))],
        "not" => arg(0).iter().map(|v| Value::Bool(!v.truth())).collect(),
        // Derivatives are not constant expressions (§4.3.3; Chromium:
        // "assigning non-constant to 'const'", probe `semantics`).
        _ => return None,
    })
}

/// The components of a folded call whose result GLSL leaves undefined
/// (§8.1, §8.2): Chromium warns "operation result is undefined for the
/// values passed in" once for each (probe `semantics`).
pub(crate) fn undefined_results(o: &Overload, args: &[(Type, &[Value])]) -> usize {
    if o.texture || o.out_params != 0 || args.is_empty() {
        return 0;
    }
    let bad: fn(&[f32]) -> bool = match o.name {
        "sqrt" => |x| x[0] < 0.0,
        "log" | "log2" | "inversesqrt" => |x| x[0] <= 0.0,
        "asin" | "acos" => |x| x[0].abs() > 1.0,
        "acosh" => |x| x[0] < 1.0,
        "atanh" => |x| x[0].abs() >= 1.0,
        "pow" => |x| x[0] < 0.0 || (x[0] == 0.0 && x[1] <= 0.0),
        _ => return 0,
    };
    let n = component_count(o.ret);
    per_component(args, n, |v| Value::Bool(bad(&floats(v))))
        .iter()
        .filter(|v| v.truth())
        .count()
}

/// The number of components of a numeric type.
fn component_count(t: Type) -> usize {
    t.as_num()
        .map_or(1, |(_, c, r)| usize::from(c) * usize::from(r))
}

/// Applies `f` to the components `i` of all arguments (a scalar argument
/// gives its one component to each), for `i` below `n`.
fn per_component(args: &[(Type, &[Value])], n: usize, f: impl Fn(&[Value]) -> Value) -> Vec<Value> {
    (0..n)
        .map(|i| {
            let v: Vec<Value> = args
                .iter()
                .map(|(_, a)| {
                    let j = if a.len() == 1 { 0 } else { i };
                    a.get(j).copied().unwrap_or(Value::Float(0.0))
                })
                .collect();
            f(&v)
        })
        .collect()
}

fn floats(v: &[Value]) -> Vec<f32> {
    v.iter().map(|x| x.f()).collect()
}

fn dot(a: &[Value], b: &[Value]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x.f() * y.f()).sum()
}

/// `abs`, `sign`, `min`, `max`, `clamp` of one component of any kind.
fn numeric(name: &str, v: &[Value]) -> Value {
    use Value as V;
    let x = v[0];
    let at = |i: usize| v.get(i).copied().unwrap_or(x);
    match (name, x) {
        ("abs", V::Int(a)) => V::Int(a.wrapping_abs()),
        ("abs", _) => V::Float(x.f().abs()),
        ("sign", V::Int(a)) => V::Int(a.signum()),
        ("sign", _) => {
            let a = x.f();
            V::Float(if a > 0.0 {
                1.0
            } else if a < 0.0 {
                -1.0
            } else {
                0.0
            })
        }
        ("min", _) => min_max(x, at(1), true),
        ("max", _) => min_max(x, at(1), false),
        // clamp = min(max(x, minVal), maxVal) (§8.3).
        (_, _) => min_max(min_max(x, at(1), false), at(2), true),
    }
}

fn min_max(a: Value, b: Value, min: bool) -> Value {
    use Value as V;
    let less = match (a, b) {
        (V::Int(x), V::Int(y)) => x < y,
        (V::Uint(x), V::Uint(y)) => x < y,
        _ => a.f() < b.f(),
    };
    // min: y if y < x, else x; max: y if x < y, else x (§8.3).
    let pick_b = if min { compare("lessThan", b, a) } else { less };
    if pick_b { b } else { a }
}

fn compare(name: &str, a: Value, b: Value) -> bool {
    use std::cmp::Ordering;
    let ord = match (a, b) {
        (Value::Int(x), Value::Int(y)) => Some(x.cmp(&y)),
        (Value::Uint(x), Value::Uint(y)) => Some(x.cmp(&y)),
        (Value::Bool(x), Value::Bool(y)) => Some(x.cmp(&y)),
        _ => a.f().partial_cmp(&b.f()),
    };
    match name {
        "lessThan" => ord == Some(Ordering::Less),
        "lessThanEqual" => matches!(ord, Some(Ordering::Less | Ordering::Equal)),
        "greaterThan" => ord == Some(Ordering::Greater),
        "greaterThanEqual" => matches!(ord, Some(Ordering::Greater | Ordering::Equal)),
        "equal" => ord == Some(Ordering::Equal),
        _ => ord != Some(Ordering::Equal),
    }
}

/// The pack functions of §8.4: the first component in the low 16 bits.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn pack(name: &str, v: &[Value]) -> u32 {
    let half = |x: f32| -> u32 {
        match name {
            "packSnorm2x16" => u32::from((x.clamp(-1.0, 1.0) * 32767.0).round() as i16 as u16),
            "packUnorm2x16" => u32::from((x.clamp(0.0, 1.0) * 65535.0).round() as u16),
            _ => u32::from(f32_to_f16(x)),
        }
    };
    let x = v.first().map_or(0.0, |a| a.f());
    let y = v.get(1).map_or(0.0, |a| a.f());
    half(x) | (half(y) << 16)
}

/// The unpack functions of §8.4.
fn unpack(name: &str, v: &[Value]) -> Vec<Value> {
    let p = match v.first() {
        Some(Value::Uint(p)) => *p,
        _ => 0,
    };
    [p & 0xffff, p >> 16]
        .map(|bits| {
            #[allow(clippy::cast_possible_truncation)]
            let bits = bits as u16;
            Value::Float(match name {
                "unpackSnorm2x16" => (f32::from(bits.cast_signed()) / 32767.0).clamp(-1.0, 1.0),
                "unpackUnorm2x16" => f32::from(bits) / 65535.0,
                _ => f16_to_f32(bits),
            })
        })
        .to_vec()
}

/// A float as an IEEE half float (round to nearest even; out of range to
/// infinity).
#[allow(clippy::cast_possible_truncation)]
fn f32_to_f16(x: f32) -> u16 {
    let bits = x.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let mant = bits & 0x007f_ffff;
    if exp == 0xff {
        return sign | 0x7c00 | if mant != 0 { 0x200 } else { 0 };
    }
    let e = exp - 127 + 15;
    if e >= 0x1f {
        return sign | 0x7c00;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = mant | 0x0080_0000;
        let shift = (14 - e) as u32;
        let half = m >> shift;
        let rest = m & ((1 << shift) - 1);
        let mid = 1 << (shift - 1);
        let round = u32::from(rest > mid || (rest == mid && half & 1 == 1));
        return sign | (half + round) as u16;
    }
    let half = ((e as u32) << 10) | (mant >> 13);
    let rest = mant & 0x1fff;
    let round = u32::from(rest > 0x1000 || (rest == 0x1000 && half & 1 == 1));
    sign | (half + round) as u16
}

/// An IEEE half float as a float.
fn f16_to_f32(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = i32::from((h >> 10) & 0x1f);
    let mant = f32::from(h & 0x3ff);
    match exp {
        0 => sign * mant * 2f32.powi(-24),
        0x1f if mant == 0.0 => sign * f32::INFINITY,
        0x1f => f32::NAN,
        e => sign * (1.0 + mant / 1024.0) * 2f32.powi(e - 15),
    }
}

/// The determinant of a square matrix in column order.
fn determinant(m: &[f32]) -> f32 {
    match m.len() {
        4 => m[0] * m[3] - m[2] * m[1],
        9 => {
            m[0] * (m[4] * m[8] - m[7] * m[5]) - m[3] * (m[1] * m[8] - m[7] * m[2])
                + m[6] * (m[1] * m[5] - m[4] * m[2])
        }
        16 => (0..4)
            .map(|c| {
                let minor: Vec<f32> = (1..4)
                    .flat_map(|col| (0..4).filter(move |&k| k != c).map(move |k| (col, k)))
                    .map(|(col, k)| m[k * 4 + col])
                    .collect();
                let sign = if c % 2 == 0 { 1.0 } else { -1.0 };
                sign * m[c * 4] * determinant(&minor)
            })
            .sum(),
        _ => 0.0,
    }
}

/// The inverse of a square matrix in column order, by cofactors.
fn inverse(m: &[f32]) -> Vec<f32> {
    let n = match m.len() {
        4 => 2,
        9 => 3,
        16 => 4,
        _ => return m.to_vec(),
    };
    let det = determinant(m);
    let at = |c: usize, r: usize| m[c * n + r];
    let mut out = vec![0.0; n * n];
    for c in 0..n {
        for r in 0..n {
            // inverse[c][r] = cofactor(r, c) / det.
            let minor: Vec<f32> = (0..n)
                .filter(|&cc| cc != r)
                .flat_map(|cc| (0..n).filter(|&rr| rr != c).map(move |rr| (cc, rr)))
                .map(|(cc, rr)| at(cc, rr))
                .collect();
            let d = if n == 2 {
                minor[0]
            } else {
                determinant(&minor)
            };
            let sign = if (r + c) % 2 == 0 { 1.0 } else { -1.0 };
            out[c * n + r] = sign * d / det;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_expands() {
        assert_eq!(overloads("sin").len(), 4);
        // min: 4 + 3 (vector, float) + 4 + 3 + 4 + 3.
        assert_eq!(overloads("min").len(), 21);
        assert_eq!(overloads("matrixCompMult").len(), 9);
        // texture: 3 x (2D, 3D, cube, 2D array) x (with and without bias)
        // + shadow 2D and cube with and without bias + 2D array shadow.
        assert_eq!(overloads("texture").len(), 24 + 4 + 1);
        let t = &overloads("textureOffset")[0];
        assert_eq!(t.offset, Some(2));
        assert!(overloads("texture").iter().any(|o| o.fragment_only));
        assert!(overloads("dFdx").iter().all(|o| o.fragment_only));
        assert_eq!(overloads("modf")[0].out_params, 0b10);
        assert!(!is_builtin_function("foo"));
        assert_eq!(
            overloads("packHalf2x16")[0].ret_precision,
            Some(Precision::High)
        );
    }

    #[test]
    fn half_floats() {
        for x in [0.0f32, 1.0, -2.5, 65504.0, 0.000_061_035_156] {
            assert_eq!(f16_to_f32(f32_to_f16(x)), x);
        }
        assert_eq!(f32_to_f16(1e6), 0x7c00);
    }

    #[test]
    fn matrices() {
        assert_eq!(determinant(&[1.0, 2.0, 3.0, 4.0]), -2.0);
        let id4: Vec<f32> = (0..16)
            .map(|i| if i % 5 == 0 { 2.0 } else { 0.0 })
            .collect();
        assert_eq!(determinant(&id4), 16.0);
        let inv = inverse(&[4.0, 0.0, 0.0, 2.0]);
        assert_eq!(inv, [0.25, 0.0, 0.0, 0.5]);
        let m3 = [2.0, 0.0, 0.0, 0.0, 4.0, 0.0, 1.0, 0.0, 1.0];
        let i3 = inverse(&m3);
        assert_eq!(i3, [0.5, 0.0, 0.0, 0.0, 0.25, 0.0, -0.5, 0.0, 1.0]);
    }
}
