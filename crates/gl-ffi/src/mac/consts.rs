//! Constants of OpenGL 4.1 that only the macOS layer uses (ADR 0179); the
//! values of the Khronos registry (`gl.xml`).

/// `GL_PRIMITIVE_RESTART` (OpenGL 4.1 §2.8.1): the restart index is the
/// value of `glPrimitiveRestartIndex`.
pub(crate) const GL_PRIMITIVE_RESTART: u32 = 0x8F9D;
/// `GL_PROGRAM_POINT_SIZE`: the point size is `gl_PointSize`, as OpenGL ES
/// always has it.
pub(crate) const GL_PROGRAM_POINT_SIZE: u32 = 0x8642;
/// `GL_TEXTURE_CUBE_MAP_SEAMLESS`: filtering across the faces of a cube
/// map, as OpenGL ES 3.0 always has it (§3.8.9.1).
pub(crate) const GL_TEXTURE_CUBE_MAP_SEAMLESS: u32 = 0x884F;
/// `GL_FRAMEBUFFER_SRGB`: writes to an sRGB attachment are encoded, as
/// OpenGL ES 3.0 always does (§4.1.8).
pub(crate) const GL_FRAMEBUFFER_SRGB: u32 = 0x8DB9;
/// `GL_POINT_SIZE_RANGE`: the range of point sizes of the core profile
/// (which has no `ALIASED_POINT_SIZE_RANGE`).
pub(crate) const GL_POINT_SIZE_RANGE: u32 = 0x0B12;
/// `GL_GENERATE_MIPMAP_HINT`: not in the core profile.
pub(crate) const GL_GENERATE_MIPMAP_HINT: u32 = 0x8192;

pub(crate) const GL_BUFFER_SIZE: u32 = 0x8764;
pub(crate) const GL_VERTEX_ATTRIB_ARRAY_SIZE: u32 = 0x8623;
pub(crate) const GL_VERTEX_ATTRIB_ARRAY_STRIDE: u32 = 0x8624;
pub(crate) const GL_VERTEX_ATTRIB_ARRAY_TYPE: u32 = 0x8625;
pub(crate) const GL_VERTEX_ATTRIB_ARRAY_POINTER: u32 = 0x8645;
pub(crate) const GL_VERTEX_ATTRIB_ARRAY_DIVISOR: u32 = 0x88FE;
pub(crate) const GL_CURRENT_PROGRAM: u32 = 0x8B8D;
pub(crate) const GL_ACTIVE_ATTRIBUTES: u32 = 0x8B89;

pub(crate) const GL_FLOAT_MAT2: u32 = 0x8B5A;
pub(crate) const GL_FLOAT_MAT3: u32 = 0x8B5B;
pub(crate) const GL_FLOAT_MAT4: u32 = 0x8B5C;
pub(crate) const GL_FLOAT_MAT2X3: u32 = 0x8B65;
pub(crate) const GL_FLOAT_MAT2X4: u32 = 0x8B66;
pub(crate) const GL_FLOAT_MAT3X2: u32 = 0x8B67;
pub(crate) const GL_FLOAT_MAT3X4: u32 = 0x8B68;
pub(crate) const GL_FLOAT_MAT4X2: u32 = 0x8B69;
pub(crate) const GL_FLOAT_MAT4X3: u32 = 0x8B6A;

// Textures (`mac/formats.rs`).
pub(crate) const GL_R8: u32 = 0x8229;
pub(crate) const GL_RG8: u32 = 0x822B;
pub(crate) const GL_RGB565: u32 = 0x8D62;
pub(crate) const GL_RGBA4: u32 = 0x8056;
pub(crate) const GL_RGB5_A1: u32 = 0x8057;
pub(crate) const GL_TEXTURE_SWIZZLE_R: u32 = 0x8E42;
pub(crate) const GL_TEXTURE_SWIZZLE_A: u32 = 0x8E45;
/// True for a texture with the storage of `glTexStorage*`.
pub(crate) const GL_TEXTURE_IMMUTABLE_FORMAT: u32 = 0x912F;
pub(crate) const GL_ZERO: u32 = 0;
pub(crate) const GL_ONE: u32 = 1;
pub(crate) const GL_GREEN: u32 = 0x1904;
pub(crate) const GL_BLUE: u32 = 0x1905;

// Mipmap levels (`mac/levels.rs`).
pub(crate) const GL_TEXTURE_BASE_LEVEL: u32 = 0x813C;
pub(crate) const GL_TEXTURE_MAX_LEVEL: u32 = 0x813D;
pub(crate) const GL_TEXTURE_WIDTH: u32 = 0x1000;
pub(crate) const GL_TEXTURE_HEIGHT: u32 = 0x1001;
pub(crate) const GL_TEXTURE_DEPTH: u32 = 0x8071;
pub(crate) const GL_TEXTURE_INTERNAL_FORMAT: u32 = 0x1003;
pub(crate) const GL_TEXTURE_BINDING_2D: u32 = 0x8069;
pub(crate) const GL_TEXTURE_BINDING_3D: u32 = 0x806A;
pub(crate) const GL_TEXTURE_BINDING_CUBE_MAP: u32 = 0x8514;
pub(crate) const GL_TEXTURE_BINDING_2D_ARRAY: u32 = 0x8C1D;
pub(crate) const GL_READ_FRAMEBUFFER_BINDING: u32 = 0x8CAA;
/// `GL_TEXTURE_CUBE_MAP` and the first and last of its face targets.
pub(crate) const GL_TEXTURE_CUBE_MAP: u32 = 0x8513;
pub(crate) const GL_TEXTURE_CUBE_MAP_POSITIVE_X: u32 = 0x8515;
pub(crate) const GL_TEXTURE_CUBE_MAP_NEGATIVE_Z: u32 = 0x851A;
pub(crate) const GL_RG16F: u32 = 0x822F;
pub(crate) const GL_R16F: u32 = 0x822D;
pub(crate) const GL_R32F: u32 = 0x822E;
pub(crate) const GL_RG32F: u32 = 0x8230;
pub(crate) const GL_RGBA16F: u32 = 0x881A;
pub(crate) const GL_RGBA32F: u32 = 0x8814;
pub(crate) const GL_R11F_G11F_B10F: u32 = 0x8C3A;
pub(crate) const GL_SRGB8_ALPHA8: u32 = 0x8C43;
pub(crate) const GL_RGB10_A2: u32 = 0x8059;

// The state and the attachments that the blits of the layer read (ADR
// 0181 section 6).
pub(crate) const GL_READ_BUFFER: u32 = 0x0C02;
pub(crate) const GL_DRAW_BUFFER0: u32 = 0x8825;
pub(crate) const GL_DRAW_FRAMEBUFFER_BINDING: u32 = 0x8CA6;
pub(crate) const GL_RENDERBUFFER_BINDING: u32 = 0x8CA7;
pub(crate) const GL_RENDERBUFFER_WIDTH: u32 = 0x8D42;
pub(crate) const GL_RENDERBUFFER_HEIGHT: u32 = 0x8D43;
pub(crate) const GL_RENDERBUFFER_SAMPLES: u32 = 0x8CAB;
pub(crate) const GL_SCISSOR_BOX: u32 = 0x0C10;
pub(crate) const GL_FRAMEBUFFER_ATTACHMENT_OBJECT_TYPE: u32 = 0x8CD0;
pub(crate) const GL_FRAMEBUFFER_ATTACHMENT_OBJECT_NAME: u32 = 0x8CD1;
pub(crate) const GL_FRAMEBUFFER_ATTACHMENT_TEXTURE_LEVEL: u32 = 0x8CD2;
pub(crate) const GL_FRAMEBUFFER_ATTACHMENT_TEXTURE_CUBE_MAP_FACE: u32 = 0x8CD3;
pub(crate) const GL_FRAMEBUFFER_ATTACHMENT_COLOR_ENCODING: u32 = 0x8210;
pub(crate) const GL_FRAMEBUFFER_ATTACHMENT_COMPONENT_TYPE: u32 = 0x8211;
/// The object type of a texture attachment.
pub(crate) const GL_TEXTURE: u32 = 0x1702;
/// The color encoding of an sRGB attachment.
pub(crate) const GL_SRGB: u32 = 0x8C40;
/// `GL_RASTERIZER_DISCARD`.
pub(crate) const GL_RASTERIZER_DISCARD: u32 = 0x8C89;
/// `GL_COLOR_WRITEMASK`.
pub(crate) const GL_COLOR_WRITEMASK: u32 = 0x0C23;
