//! The limits of the checker: the bounds against hostile shaders (ADR 0061
//! section 2) and the WebGL limits that the checks use (ADR 0060 section 6).
//! The dialect of the emitted text travels with them.

use crate::Dialect;

/// The shader extensions that a context enabled with `getExtension`
/// (ADR 0180 section 5): a GLSL ES 1.00 shader may turn each on with
/// `#extension`. A WebGL 2 context has none of them (Chrome, measured: the
/// directive says "extension is not supported" there).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extensions {
    /// `OES_standard_derivatives`: `GL_OES_standard_derivatives`.
    pub standard_derivatives: bool,
    /// `EXT_shader_texture_lod`: `GL_EXT_shader_texture_lod`.
    pub shader_texture_lod: bool,
    /// `EXT_frag_depth`: `GL_EXT_frag_depth`.
    pub frag_depth: bool,
    /// `WEBGL_draw_buffers`: `GL_EXT_draw_buffers`.
    pub draw_buffers: bool,
}

/// The limits of a compile. `Limits::default()` holds swb's values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The longest source, in UTF-16 code units.
    pub source_length: usize,
    /// Preprocessing tokens after macro expansion: the tokens that macro
    /// replacement makes plus the tokens that reach the parser.
    pub expanded_tokens: usize,
    /// Nested macro expansions in progress.
    pub macro_nesting: usize,
    /// Macro definitions.
    pub macros: usize,
    /// Parameters of one macro.
    pub macro_parameters: usize,
    /// Nested `#if`, `#ifdef` and `#ifndef` groups.
    pub conditional_nesting: usize,
    /// Nesting of the parser (parentheses, blocks, statements, calls,
    /// operators) and of `#if` expressions: one counter for all.
    pub nesting: usize,
    /// The longest token, identifier and macro name (WebGL 2 §5.3.1, GLSL
    /// ES 3.00 §3.5 and §3.9).
    pub token_length: usize,
    /// Struct nesting levels (WebGL 1 §6.22).
    pub struct_nesting: usize,
    /// Elements of one array (step 4c).
    pub array_size: u32,
    /// Components of the private variables of a shader (step 4c).
    pub private_components: u32,
    /// Function definitions of a shader.
    pub functions: usize,
    /// `MAX_VERTEX_ATTRIBS`.
    pub max_vertex_attribs: u32,
    /// `MAX_VERTEX_UNIFORM_VECTORS`.
    pub max_vertex_uniform_vectors: u32,
    /// `MAX_FRAGMENT_UNIFORM_VECTORS`.
    pub max_fragment_uniform_vectors: u32,
    /// `MAX_VARYING_VECTORS`.
    pub max_varying_vectors: u32,
    /// `MAX_VERTEX_OUTPUT_COMPONENTS`.
    pub max_vertex_output_components: u32,
    /// `MAX_FRAGMENT_INPUT_COMPONENTS`.
    pub max_fragment_input_components: u32,
    /// `MAX_VERTEX_TEXTURE_IMAGE_UNITS`.
    pub max_vertex_texture_image_units: u32,
    /// `MAX_TEXTURE_IMAGE_UNITS`.
    pub max_texture_image_units: u32,
    /// `MAX_COMBINED_TEXTURE_IMAGE_UNITS`.
    pub max_combined_texture_image_units: u32,
    /// `MAX_DRAW_BUFFERS`.
    pub max_draw_buffers: u32,
    /// `MAX_VERTEX_UNIFORM_BLOCKS`.
    pub max_vertex_uniform_blocks: u32,
    /// `MAX_FRAGMENT_UNIFORM_BLOCKS`.
    pub max_fragment_uniform_blocks: u32,
    /// `MAX_COMBINED_UNIFORM_BLOCKS`.
    pub max_combined_uniform_blocks: u32,
    /// `MAX_UNIFORM_BLOCK_SIZE`, in bytes.
    pub max_uniform_block_size: u32,
    /// `MIN_PROGRAM_TEXEL_OFFSET`.
    pub min_program_texel_offset: i32,
    /// `MAX_PROGRAM_TEXEL_OFFSET`.
    pub max_program_texel_offset: i32,
    /// The dialect of the emitted text: GLSL ES 3.00 by default; a caller
    /// whose text goes to the system's driver sets [`Dialect::native`].
    pub dialect: Dialect,
    /// The context is WebGL 1: `#version 300 es` is not a version of it,
    /// and `gl_FragData` without `GL_EXT_draw_buffers` writes every draw
    /// buffer (ADR 0180 section 5).
    pub webgl1: bool,
    /// The shader extensions that the context enabled.
    pub extensions: Extensions,
}

impl Limits {
    /// The value of `gl_MaxDrawBuffers` in a GLSL ES 1.00 shader (Chrome,
    /// measured): one in a WebGL 1 context without `WEBGL_draw_buffers`,
    /// else the limit of the context.
    pub(crate) fn essl1_max_draw_buffers(&self) -> u32 {
        if self.webgl1 && !self.extensions.draw_buffers {
            1
        } else {
            self.max_draw_buffers
        }
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            source_length: 1 << 20,
            expanded_tokens: 1 << 20,
            macro_nesting: 256,
            macros: 65_536,
            macro_parameters: 256,
            conditional_nesting: 256,
            nesting: 256,
            token_length: 1024,
            struct_nesting: 4,
            array_size: 65_536,
            private_components: 1 << 20,
            functions: 4096,
            max_vertex_attribs: 16,
            max_vertex_uniform_vectors: 1024,
            max_fragment_uniform_vectors: 1024,
            max_varying_vectors: 31,
            max_vertex_output_components: 128,
            max_fragment_input_components: 128,
            max_vertex_texture_image_units: 32,
            max_texture_image_units: 32,
            max_combined_texture_image_units: 64,
            max_draw_buffers: 6,
            max_vertex_uniform_blocks: 12,
            max_fragment_uniform_blocks: 12,
            max_combined_uniform_blocks: 24,
            max_uniform_block_size: 16_384,
            min_program_texel_offset: -8,
            max_program_texel_offset: 7,
            dialect: Dialect::Es300,
            webgl1: false,
            extensions: Extensions::default(),
        }
    }
}
