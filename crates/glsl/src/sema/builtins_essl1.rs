//! The built-in functions of GLSL ES 1.00 chapter 8 and of the extensions
//! `GL_OES_standard_derivatives` and `GL_EXT_shader_texture_lod`, with
//! every overload
//! (<https://registry.khronos.org/OpenGL/specs/es/2.0/GLSL_ES_Specification_1.00.pdf>,
//! <https://registry.khronos.org/OpenGL/extensions/OES/OES_standard_derivatives.txt>,
//! <https://registry.khronos.org/OpenGL/extensions/EXT/EXT_shader_texture_lod.txt>).
//!
//! The table is written by hand from the prototypes of §8.1 to §8.7 and of
//! the extensions, in the notation of `builtins.rs`. More marks: `vert `
//! for the functions that only vertex shaders have (§8.7: the `Lod`
//! functions), `NAME: ` for the functions of an extension (Chromium has
//! them in fragment shaders only, measured), and `-> name` for the
//! function of GLSL ES 3.00 that does the same, which the emitter writes.

/// The prototypes, one per line.
pub(super) const TABLE: &str = "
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
genType sign(genType x)
genType floor(genType x)
genType ceil(genType x)
genType fract(genType x)
genType mod(genType x, float y)
genType mod(genType x, genType y)
genType min(genType x, genType y)
genType min(genType x, float y)
genType max(genType x, genType y)
genType max(genType x, float y)
genType clamp(genType x, genType minVal, genType maxVal)
genType clamp(genType x, float minVal, float maxVal)
genType mix(genType x, genType y, genType a)
genType mix(genType x, genType y, float a)
genType step(genType edge, genType x)
genType step(float edge, genType x)
genType smoothstep(genType edge0, genType edge1, genType x)
genType smoothstep(float edge0, float edge1, genType x)
# 8.4 Geometric functions
float length(genType x)
float distance(genType p0, genType p1)
float dot(genType x, genType y)
vec3 cross(vec3 x, vec3 y)
genType normalize(genType x)
genType faceforward(genType N, genType I, genType Nref)
genType reflect(genType I, genType N)
genType refract(genType I, genType N, float eta)
# 8.5 Matrix functions
mat2 matrixCompMult(mat2 x, mat2 y)
mat3 matrixCompMult(mat3 x, mat3 y)
mat4 matrixCompMult(mat4 x, mat4 y)
# 8.6 Vector relational functions
bvec lessThan(vec x, vec y)
bvec lessThan(ivec x, ivec y)
bvec lessThanEqual(vec x, vec y)
bvec lessThanEqual(ivec x, ivec y)
bvec greaterThan(vec x, vec y)
bvec greaterThan(ivec x, ivec y)
bvec greaterThanEqual(vec x, vec y)
bvec greaterThanEqual(ivec x, ivec y)
bvec equal(vec x, vec y)
bvec equal(ivec x, ivec y)
bvec equal(bvec x, bvec y)
bvec notEqual(vec x, vec y)
bvec notEqual(ivec x, ivec y)
bvec notEqual(bvec x, bvec y)
bool any(bvec x)
bool all(bvec x)
bvec not(bvec x)
# 8.7 Texture lookup functions
vec4 texture2D(sampler2D sampler, vec2 coord [, float bias]) -> texture
vec4 texture2DProj(sampler2D sampler, vec3 coord [, float bias]) -> textureProj
vec4 texture2DProj(sampler2D sampler, vec4 coord [, float bias]) -> textureProj
vert vec4 texture2DLod(sampler2D sampler, vec2 coord, float lod) -> textureLod
vert vec4 texture2DProjLod(sampler2D sampler, vec3 coord, float lod) -> textureProjLod
vert vec4 texture2DProjLod(sampler2D sampler, vec4 coord, float lod) -> textureProjLod
vec4 textureCube(samplerCube sampler, vec3 coord [, float bias]) -> texture
vert vec4 textureCubeLod(samplerCube sampler, vec3 coord, float lod) -> textureLod
# GL_OES_standard_derivatives
GL_OES_standard_derivatives: genType dFdx(genType p)
GL_OES_standard_derivatives: genType dFdy(genType p)
GL_OES_standard_derivatives: genType fwidth(genType p)
# GL_EXT_shader_texture_lod
GL_EXT_shader_texture_lod: vec4 texture2DLodEXT(sampler2D sampler, vec2 coord, float lod) -> textureLod
GL_EXT_shader_texture_lod: vec4 texture2DProjLodEXT(sampler2D sampler, vec3 coord, float lod) -> textureProjLod
GL_EXT_shader_texture_lod: vec4 texture2DProjLodEXT(sampler2D sampler, vec4 coord, float lod) -> textureProjLod
GL_EXT_shader_texture_lod: vec4 textureCubeLodEXT(samplerCube sampler, vec3 coord, float lod) -> textureLod
GL_EXT_shader_texture_lod: vec4 texture2DGradEXT(sampler2D sampler, vec2 P, vec2 dPdx, vec2 dPdy) -> textureGrad
GL_EXT_shader_texture_lod: vec4 texture2DProjGradEXT(sampler2D sampler, vec3 P, vec2 dPdx, vec2 dPdy) -> textureProjGrad
GL_EXT_shader_texture_lod: vec4 texture2DProjGradEXT(sampler2D sampler, vec4 P, vec2 dPdx, vec2 dPdy) -> textureProjGrad
GL_EXT_shader_texture_lod: vec4 textureCubeGradEXT(samplerCube sampler, vec3 P, vec3 dPdx, vec3 dPdy) -> textureGrad
";

#[cfg(test)]
mod tests {
    use super::super::builtins::{essl1_overloads, expand_table};
    use super::TABLE;

    #[test]
    fn the_table_expands() {
        let map = expand_table(TABLE);
        // Each line gives at least one overload: count the names.
        let names: std::collections::HashSet<&str> = TABLE
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| l.split('(').next())
            .filter_map(|l| l.split_whitespace().last())
            .collect();
        for name in names {
            assert!(map.contains_key(name), "{name}");
        }
        assert_eq!(essl1_overloads("texture2D").len(), 2);
        assert_eq!(essl1_overloads("texture2D")[0].emit, "texture");
        assert!(essl1_overloads("texture2D")[1].fragment_only);
        assert!(essl1_overloads("texture2DLod")[0].vertex_only);
        assert_eq!(essl1_overloads("dFdx").len(), 4);
        assert!(essl1_overloads("dFdx")[0].extension.is_some());
        assert_eq!(essl1_overloads("mod").len(), 7);
        assert_eq!(essl1_overloads("textureLod").len(), 0);
    }
}
