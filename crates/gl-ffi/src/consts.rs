//! The EGL and OpenGL ES constants that the crate uses: the values of the
//! EGL 1.5 and OpenGL ES 3.0.6 specifications and of the named extensions
//! (the same values as the Khronos registry's `egl.xml` and `gl.xml`).

#![allow(missing_docs, reason = "the names of the specifications")]
#![cfg_attr(
    target_os = "macos",
    allow(
        dead_code,
        reason = "macOS has no EGL and no robustness queries (ADR 0179)"
    )
)]

// EGL 1.5 and extensions.
pub(crate) const EGL_TRUE: u32 = 1;
pub(crate) const EGL_NONE: i32 = 0x3038;
pub(crate) const EGL_VENDOR: i32 = 0x3053;
pub(crate) const EGL_VERSION: i32 = 0x3054;
pub(crate) const EGL_EXTENSIONS: i32 = 0x3055;
pub(crate) const EGL_CLIENT_APIS: i32 = 0x308D;
pub(crate) const EGL_RENDERABLE_TYPE: i32 = 0x3040;
pub(crate) const EGL_SURFACE_TYPE: i32 = 0x3033;
pub(crate) const EGL_OPENGL_ES3_BIT: i32 = 0x0040;
pub(crate) const EGL_OPENGL_ES_API: u32 = 0x30A0;
pub(crate) const EGL_CONTEXT_MAJOR_VERSION: i32 = 0x3098;
pub(crate) const EGL_CONTEXT_MINOR_VERSION: i32 = 0x30FB;
pub(crate) const EGL_CONTEXT_OPENGL_ROBUST_ACCESS: i32 = 0x31B2;
pub(crate) const EGL_CONTEXT_OPENGL_RESET_NOTIFICATION_STRATEGY: i32 = 0x31BD;
pub(crate) const EGL_CONTEXT_OPENGL_ROBUST_ACCESS_EXT: i32 = 0x30BF;
pub(crate) const EGL_CONTEXT_OPENGL_RESET_NOTIFICATION_STRATEGY_EXT: i32 = 0x3138;
pub(crate) const EGL_LOSE_CONTEXT_ON_RESET: i32 = 0x31BF;
pub(crate) const EGL_PLATFORM_DEVICE_EXT: u32 = 0x313F;
pub(crate) const EGL_PLATFORM_SURFACELESS_MESA: u32 = 0x31DD;

// OpenGL ES 3.0 (also the WebGL 2.0 values).
pub const GL_NO_ERROR: u32 = 0;
pub const GL_INVALID_OPERATION: u32 = 0x0502;
pub const GL_OUT_OF_MEMORY: u32 = 0x0505;
pub const GL_CONTEXT_LOST: u32 = 0x0507;

pub const GL_DEPTH_BUFFER_BIT: u32 = 0x0100;
pub const GL_STENCIL_BUFFER_BIT: u32 = 0x0400;
pub const GL_COLOR_BUFFER_BIT: u32 = 0x4000;
pub const GL_POINTS: u32 = 0x0000;
pub const GL_LINES: u32 = 0x0001;
pub const GL_TRIANGLES: u32 = 0x0004;
pub const GL_SCISSOR_TEST: u32 = 0x0C11;

pub const GL_VENDOR: u32 = 0x1F00;
pub const GL_RENDERER: u32 = 0x1F01;
pub const GL_VERSION: u32 = 0x1F02;
pub(crate) const GL_EXTENSIONS: u32 = 0x1F03;
pub const GL_SHADING_LANGUAGE_VERSION: u32 = 0x8B8C;
pub(crate) const GL_NUM_EXTENSIONS: u32 = 0x821D;

pub const GL_ARRAY_BUFFER: u32 = 0x8892;
pub const GL_ELEMENT_ARRAY_BUFFER: u32 = 0x8893;
/// `ELEMENT_ARRAY_BUFFER_BINDING`.
pub(crate) const GL_ELEMENT_ARRAY_BUFFER_BINDING: u32 = 0x8895;
/// `VERTEX_ATTRIB_ARRAY_BUFFER_BINDING`.
pub(crate) const GL_VERTEX_ATTRIB_ARRAY_BUFFER_BINDING: u32 = 0x889F;
pub(crate) const GL_COPY_READ_BUFFER: u32 = 0x8F36;
pub const GL_COPY_WRITE_BUFFER: u32 = 0x8F37;
pub const GL_UNIFORM_BUFFER: u32 = 0x8A11;
/// `UNIFORM_BUFFER_BINDING`, `UNIFORM_BUFFER_START` and
/// `UNIFORM_BUFFER_SIZE` of an indexed binding.
pub const GL_UNIFORM_BUFFER_BINDING: u32 = 0x8A28;
pub const GL_UNIFORM_BUFFER_START: u32 = 0x8A29;
pub const GL_UNIFORM_BUFFER_SIZE: u32 = 0x8A2A;
pub(crate) const GL_ACTIVE_UNIFORM_BLOCKS: u32 = 0x8A36;
pub const GL_UNIFORM_BLOCK_BINDING: u32 = 0x8A3F;
pub(crate) const GL_UNIFORM_BLOCK_DATA_SIZE: u32 = 0x8A40;
/// `INVALID_INDEX`: no uniform block of the name.
pub(crate) const GL_INVALID_INDEX: u32 = 0xFFFF_FFFF;
pub const GL_PIXEL_PACK_BUFFER: u32 = 0x88EB;
pub const GL_PIXEL_UNPACK_BUFFER: u32 = 0x88EC;
pub const GL_TRANSFORM_FEEDBACK_BUFFER: u32 = 0x8C8E;
pub(crate) const GL_MAP_READ_BIT: u32 = 0x0001;
pub const GL_COLOR: u32 = 0x1800;
pub const GL_DEPTH: u32 = 0x1801;
pub const GL_STENCIL: u32 = 0x1802;
pub const GL_FRONT: u32 = 0x0404;
pub const GL_STATIC_DRAW: u32 = 0x88E4;

pub(crate) const GL_BYTE: u32 = 0x1400;
pub const GL_UNSIGNED_BYTE: u32 = 0x1401;
pub(crate) const GL_SHORT: u32 = 0x1402;
pub const GL_UNSIGNED_SHORT: u32 = 0x1403;
pub(crate) const GL_INT: u32 = 0x1404;
pub const GL_UNSIGNED_INT: u32 = 0x1405;
pub const GL_FLOAT: u32 = 0x1406;
pub(crate) const GL_HALF_FLOAT: u32 = 0x140B;
pub(crate) const GL_FIXED: u32 = 0x140C;
pub(crate) const GL_UNSIGNED_SHORT_4_4_4_4: u32 = 0x8033;
pub(crate) const GL_UNSIGNED_SHORT_5_5_5_1: u32 = 0x8034;
pub(crate) const GL_UNSIGNED_SHORT_5_6_5: u32 = 0x8363;
pub(crate) const GL_UNSIGNED_INT_2_10_10_10_REV: u32 = 0x8368;
pub(crate) const GL_INT_2_10_10_10_REV: u32 = 0x8D9F;
pub(crate) const GL_UNSIGNED_INT_10F_11F_11F_REV: u32 = 0x8C3B;
pub(crate) const GL_UNSIGNED_INT_5_9_9_9_REV: u32 = 0x8C3E;
pub(crate) const GL_UNSIGNED_INT_24_8: u32 = 0x84FA;
pub(crate) const GL_FLOAT_32_UNSIGNED_INT_24_8_REV: u32 = 0x8DAD;

pub(crate) const GL_DEPTH_COMPONENT: u32 = 0x1902;
pub const GL_RED: u32 = 0x1903;
pub(crate) const GL_ALPHA: u32 = 0x1906;
pub const GL_RGB: u32 = 0x1907;
pub const GL_RGBA: u32 = 0x1908;
pub const GL_LUMINANCE: u32 = 0x1909;
pub(crate) const GL_LUMINANCE_ALPHA: u32 = 0x190A;
pub(crate) const GL_RG: u32 = 0x8227;
pub(crate) const GL_RG_INTEGER: u32 = 0x8228;
pub(crate) const GL_RED_INTEGER: u32 = 0x8D94;
pub(crate) const GL_RGB_INTEGER: u32 = 0x8D98;
pub(crate) const GL_RGBA_INTEGER: u32 = 0x8D99;
pub(crate) const GL_DEPTH_STENCIL: u32 = 0x84F9;

pub(crate) const GL_PACK_ALIGNMENT: u32 = 0x0D05;
pub(crate) const GL_PACK_ROW_LENGTH: u32 = 0x0D02;
pub(crate) const GL_PACK_SKIP_ROWS: u32 = 0x0D03;
pub(crate) const GL_PACK_SKIP_PIXELS: u32 = 0x0D04;
pub(crate) const GL_UNPACK_ALIGNMENT: u32 = 0x0CF5;
pub(crate) const GL_UNPACK_ROW_LENGTH: u32 = 0x0CF2;
pub(crate) const GL_UNPACK_SKIP_ROWS: u32 = 0x0CF3;
pub(crate) const GL_UNPACK_SKIP_PIXELS: u32 = 0x0CF4;
pub(crate) const GL_UNPACK_IMAGE_HEIGHT: u32 = 0x806E;
pub(crate) const GL_UNPACK_SKIP_IMAGES: u32 = 0x806D;

pub const GL_TEXTURE_2D: u32 = 0x0DE1;
pub const GL_TEXTURE_3D: u32 = 0x806F;
pub const GL_TEXTURE_2D_ARRAY: u32 = 0x8C1A;
pub(crate) const GL_TEXTURE0: u32 = 0x84C0;
pub const GL_RGBA8: u32 = 0x8058;
pub const GL_RGB8: u32 = 0x8051;
pub const GL_DEPTH24_STENCIL8: u32 = 0x88F0;

pub const GL_FRAMEBUFFER: u32 = 0x8D40;
pub const GL_READ_FRAMEBUFFER: u32 = 0x8CA8;
pub const GL_DRAW_FRAMEBUFFER: u32 = 0x8CA9;
pub(crate) const GL_RENDERBUFFER: u32 = 0x8D41;
pub(crate) const GL_SAMPLES: u32 = 0x80A9;
pub(crate) const GL_NUM_SAMPLE_COUNTS: u32 = 0x9380;
pub(crate) const GL_ANY_SAMPLES_PASSED: u32 = 0x8C2F;
pub(crate) const GL_ANY_SAMPLES_PASSED_CONSERVATIVE: u32 = 0x8D6A;
pub(crate) const GL_TRANSFORM_FEEDBACK_PRIMITIVES_WRITTEN: u32 = 0x8C88;
pub(crate) const GL_QUERY_RESULT: u32 = 0x8866;
pub(crate) const GL_QUERY_RESULT_AVAILABLE: u32 = 0x8867;
pub const GL_COLOR_ATTACHMENT0: u32 = 0x8CE0;
pub const GL_DEPTH_ATTACHMENT: u32 = 0x8D00;
pub const GL_DEPTH_STENCIL_ATTACHMENT: u32 = 0x821A;
pub const GL_FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
pub const GL_NEAREST: u32 = 0x2600;
pub const GL_LINEAR: u32 = 0x2601;
pub const GL_NONE: u32 = 0;
pub const GL_BACK: u32 = 0x0405;

pub const GL_FRAGMENT_SHADER: u32 = 0x8B30;
pub const GL_VERTEX_SHADER: u32 = 0x8B31;
pub(crate) const GL_COMPILE_STATUS: u32 = 0x8B81;
pub(crate) const GL_LINK_STATUS: u32 = 0x8B82;
pub(crate) const GL_INFO_LOG_LENGTH: u32 = 0x8B84;
pub const GL_HIGH_FLOAT: u32 = 0x8DF2;

pub(crate) const GL_SYNC_GPU_COMMANDS_COMPLETE: u32 = 0x9117;
pub(crate) const GL_SYNC_FLUSH_COMMANDS_BIT: u32 = 0x0001;
pub const GL_ALREADY_SIGNALED: u32 = 0x911A;
pub const GL_TIMEOUT_EXPIRED: u32 = 0x911B;
pub const GL_CONDITION_SATISFIED: u32 = 0x911C;

pub(crate) const GL_CONTEXT_ROBUST_ACCESS: u32 = 0x90F3;
pub(crate) const GL_RESET_NOTIFICATION_STRATEGY: u32 = 0x8256;
pub(crate) const GL_LOSE_CONTEXT_ON_RESET: u32 = 0x8252;
pub const GL_GUILTY_CONTEXT_RESET: u32 = 0x8253;
pub const GL_INNOCENT_CONTEXT_RESET: u32 = 0x8254;
pub const GL_UNKNOWN_CONTEXT_RESET: u32 = 0x8255;

// Limits (`get_limit`, `limits.rs`).
pub(crate) const GL_SUBPIXEL_BITS: u32 = 0x0D50;
pub const GL_MAX_TEXTURE_SIZE: u32 = 0x0D33;
pub const GL_MAX_VIEWPORT_DIMS: u32 = 0x0D3A;
pub(crate) const GL_ALIASED_POINT_SIZE_RANGE: u32 = 0x846D;
pub(crate) const GL_ALIASED_LINE_WIDTH_RANGE: u32 = 0x846E;
pub(crate) const GL_MAX_3D_TEXTURE_SIZE: u32 = 0x8073;
pub(crate) const GL_MAX_ELEMENTS_VERTICES: u32 = 0x80E8;
pub(crate) const GL_MAX_ELEMENTS_INDICES: u32 = 0x80E9;
pub(crate) const GL_MAX_TEXTURE_LOD_BIAS: u32 = 0x84FD;
pub(crate) const GL_MAX_RENDERBUFFER_SIZE: u32 = 0x84E8;
pub(crate) const GL_MAX_CUBE_MAP_TEXTURE_SIZE: u32 = 0x851C;
pub(crate) const GL_MAX_DRAW_BUFFERS: u32 = 0x8824;
pub(crate) const GL_MAX_VERTEX_ATTRIBS: u32 = 0x8869;
pub(crate) const GL_MAX_TEXTURE_IMAGE_UNITS: u32 = 0x8872;
pub(crate) const GL_MAX_ARRAY_TEXTURE_LAYERS: u32 = 0x88FF;
pub(crate) const GL_MIN_PROGRAM_TEXEL_OFFSET: u32 = 0x8904;
pub(crate) const GL_MAX_PROGRAM_TEXEL_OFFSET: u32 = 0x8905;
pub(crate) const GL_MAX_VERTEX_UNIFORM_BLOCKS: u32 = 0x8A2B;
pub(crate) const GL_MAX_FRAGMENT_UNIFORM_BLOCKS: u32 = 0x8A2D;
pub const GL_MAX_COMBINED_UNIFORM_BLOCKS: u32 = 0x8A2E;
pub(crate) const GL_MAX_UNIFORM_BUFFER_BINDINGS: u32 = 0x8A2F;
pub const GL_MAX_UNIFORM_BLOCK_SIZE: u32 = 0x8A30;
pub(crate) const GL_UNIFORM_BUFFER_OFFSET_ALIGNMENT: u32 = 0x8A34;
pub(crate) const GL_MAX_FRAGMENT_UNIFORM_COMPONENTS: u32 = 0x8B49;
pub(crate) const GL_MAX_VERTEX_UNIFORM_COMPONENTS: u32 = 0x8B4A;
pub(crate) const GL_MAX_VARYING_COMPONENTS: u32 = 0x8B4B;
pub(crate) const GL_MAX_VERTEX_TEXTURE_IMAGE_UNITS: u32 = 0x8B4C;
pub(crate) const GL_MAX_COMBINED_TEXTURE_IMAGE_UNITS: u32 = 0x8B4D;
pub(crate) const GL_MAX_TRANSFORM_FEEDBACK_INTERLEAVED_COMPONENTS: u32 = 0x8C8A;
pub(crate) const GL_MAX_TRANSFORM_FEEDBACK_SEPARATE_ATTRIBS: u32 = 0x8C8B;
pub(crate) const GL_MAX_TRANSFORM_FEEDBACK_SEPARATE_COMPONENTS: u32 = 0x8C80;
pub(crate) const GL_MAX_COLOR_ATTACHMENTS: u32 = 0x8CDF;
pub(crate) const GL_MAX_SAMPLES: u32 = 0x8D57;
pub(crate) const GL_MAX_ELEMENT_INDEX: u32 = 0x8D6B;
pub(crate) const GL_MAX_VERTEX_UNIFORM_VECTORS: u32 = 0x8DFB;
pub(crate) const GL_MAX_VARYING_VECTORS: u32 = 0x8DFC;
pub(crate) const GL_MAX_FRAGMENT_UNIFORM_VECTORS: u32 = 0x8DFD;
pub(crate) const GL_MAX_SERVER_WAIT_TIMEOUT: u32 = 0x9111;
pub(crate) const GL_MAX_VERTEX_OUTPUT_COMPONENTS: u32 = 0x9122;
pub(crate) const GL_MAX_FRAGMENT_INPUT_COMPONENTS: u32 = 0x9125;
