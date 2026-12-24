//! The command records of a command buffer (ADR 0060 section 3): one
//! record per OpenGL ES operation that the GPU process runs (M23 steps 5a
//! and 5b),
//! the browser's encoder and the GPU process's checking decoder.
//!
//! A record is a header of 8 bytes (the operation `u32` and the length of
//! the payload `u32`, little endian) and the payload. Object ids are the
//! browser's `u32` ids per context (0 is "none"); the first record of a
//! buffer, and each switch, is [`Command::UseContext`]. Data up to 64 KiB
//! is inline; larger data is a range of the transfer area.
//!
//! The decoder reads a private copy of the flushed bytes (the GPU process
//! copies them out of shared memory once, before any check) and checks
//! every length against the record and the buffer, every range against the
//! size of the transfer area that the caller gives, every id against the
//! caller's table ([`Ids`]), and every enum against the protocol's sets
//! (`enums.rs`). A bad record gives an [`Error`], never a panic; the GPU
//! process then ends the context.

use crate::Error;
use crate::enums::{
    Attachment, AttribType, BlendEquation, BlendFactor, BufferTarget, BufferUsage, CLEAR_BITS,
    Capability, ColorBuffer, CompareFunc, DrawMode, Face, FramebufferTarget, FrontFace, HintMode,
    HintTarget, ImageTarget, IndexType, InternalFormat, PixelFormat, PixelType, QueryTarget,
    RenderbufferFormat, ShaderKind, SizedFormat, StencilAction, TextureImageTarget,
    TextureParameter, TextureTarget,
};
use crate::wire::{Reader, Writer};

mod ext;
mod feedback;

pub use ext::{DRAWING_FORMATS, ExtCommand};
pub use feedback::{
    FeedbackCommand, MAX_FEEDBACK_BUFFERS, MAX_FEEDBACK_NAME, MAX_FEEDBACK_VARYINGS,
    decode_varying_names, encode_varying_names,
};

/// The largest data that a record holds inline (ADR 0060 section 2).
pub const INLINE_DATA_MAX: usize = 64 << 10;
/// The protocol's cap of vertex attributes (ADR 0060 section 6).
pub const MAX_VERTEX_ATTRIBS: u32 = 16;
/// The protocol's cap of texture units (`MAX_COMBINED_TEXTURE_IMAGE_UNITS`).
pub const MAX_TEXTURE_UNITS: u32 = 64;
/// The protocol's cap of draw buffers.
pub const MAX_DRAW_BUFFERS: usize = 6;
/// The largest side of a 2D texture or a cube map face (`MAX_TEXTURE_SIZE`).
pub const MAX_TEXTURE_SIZE: u32 = 16384;
/// The largest side and layer count of 3D and array textures.
pub const MAX_3D_TEXTURE_SIZE: u32 = 2048;
/// The most mipmap levels (`log2(16384) + 1`).
pub const MAX_LEVELS: u32 = 15;
/// The largest stride of `vertexAttribPointer` (WebGL 1 §6.9).
pub const MAX_STRIDE: u32 = 255;
/// The most values of one `uniform*` record.
pub const MAX_UNIFORM_VALUES: u32 = 16384;
/// The most uniform names of one program.
pub const MAX_UNIFORMS: u32 = 4096;
/// The longest uniform name (GLSL ES 3.00 §3.7: 1024 characters, plus the
/// members and indices of the emitted name).
pub const MAX_UNIFORM_NAME: usize = 2048;
/// The most uniform elements of one program, all names together (the
/// GPU process resolves each with `glGetUniformLocation`; the uniform
/// vector limits of both stages are 1024 each, ADR 0060 section 6).
pub const MAX_UNIFORM_ELEMENTS: u64 = 8192;
/// The longest shader source of a record (the GPU process copies it into
/// its own memory): the checker's 1 Mi UTF-16 units as UTF-8 (at most 3
/// MiB) and room for what the emitter adds.
pub const MAX_SHADER_SOURCE: u64 = 16 << 20;
/// The most samples of a renderbuffer that the protocol allows (the GPU
/// process checks the driver's own `MAX_SAMPLES`).
pub const MAX_SAMPLES: u32 = 16;

/// The protocol's cap of the binding points of `UNIFORM_BUFFER` (the GPU
/// process checks the driver's own `MAX_UNIFORM_BUFFER_BINDINGS`).
pub const MAX_UNIFORM_BUFFER_BINDINGS: u32 = 256;

/// The longest uniform list of a record: [`MAX_UNIFORMS`] names of
/// [`MAX_UNIFORM_NAME`] bytes with their lengths and sizes.
pub const MAX_UNIFORM_LIST: u64 = 4 + MAX_UNIFORMS as u64 * (8 + MAX_UNIFORM_NAME as u64);

/// The kinds of ids that the decoder checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IdKind {
    /// A context of the channel.
    Context,
    /// A buffer of the current context.
    Buffer,
    /// A texture of the current context.
    Texture,
    /// A framebuffer of the current context.
    Framebuffer,
    /// A shader of the current context.
    Shader,
    /// A program of the current context.
    Program,
    /// The index of a uniform element of the current program (the order
    /// of the names of its `LinkProgram`).
    Uniform,
    /// A vertex array object of the current context.
    VertexArray,
    /// A sampler object of the current context.
    Sampler,
    /// A renderbuffer of the current context.
    Renderbuffer,
    /// A query object of the current context.
    Query,
    /// A transform feedback object of the current context.
    TransformFeedback,
}

/// The ids that exist, as the GPU process knows them when it decodes a
/// record (it applies each record before it decodes the next).
pub trait Ids {
    /// True if `id` of `kind` exists.
    fn contains(&self, kind: IdKind, id: u32) -> bool;
}

/// Bytes of a command: inline in the record, or a range of the transfer
/// area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Data<'a> {
    /// At most [`INLINE_DATA_MAX`] bytes.
    Inline(&'a [u8]),
    /// A range of the transfer area.
    Transfer {
        /// The offset in the area.
        offset: u64,
        /// The length.
        len: u64,
    },
}

impl Data<'_> {
    /// The length in bytes.
    pub fn len(&self) -> u64 {
        match self {
            Data::Inline(bytes) => bytes.len() as u64,
            Data::Transfer { len, .. } => *len,
        }
    }

    /// True for no bytes.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The contents of `bufferData`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferSource<'a> {
    /// The bytes.
    Data(Data<'a>),
    /// A size: the GPU process fills the buffer with zeros (WebGL 1 §5.14.5).
    Zeroed(u64),
}

/// Four values of one type: a generic vertex attribute's current value
/// (`vertexAttrib*`) or a color of `clearBuffer*`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Vec4Value {
    /// `vertexAttrib*f`, `clearBufferfv`.
    Float([f32; 4]),
    /// `vertexAttribI4i`, `clearBufferiv`.
    Int([i32; 4]),
    /// `vertexAttribI4ui`, `clearBufferuiv`.
    Uint([u32; 4]),
}

/// What a `clearBuffer*` record clears.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ClearValue {
    /// A color buffer (`COLOR`), with the type of its format.
    Color(Vec4Value),
    /// `clearBufferfv(DEPTH)`.
    Depth(f32),
    /// `clearBufferiv(STENCIL)`.
    Stencil(i32),
    /// `clearBufferfi(DEPTH_STENCIL)`.
    DepthStencil {
        /// The depth.
        depth: f32,
        /// The stencil value.
        stencil: i32,
    },
}

/// The values of a `uniform*` record.
#[derive(Clone, Debug, PartialEq)]
pub enum UniformValues {
    /// `uniform{components}f[v]`.
    Float {
        /// 1 to 4.
        components: u8,
        /// A non-empty multiple of `components`.
        values: Vec<f32>,
    },
    /// `uniform{components}i[v]`, also for samplers.
    Int {
        /// 1 to 4.
        components: u8,
        /// A non-empty multiple of `components`.
        values: Vec<i32>,
    },
    /// `uniform{components}ui[v]`.
    Uint {
        /// 1 to 4.
        components: u8,
        /// A non-empty multiple of `components`.
        values: Vec<u32>,
    },
    /// `uniformMatrix{columns}x{rows}fv` with `transpose` false: the browser
    /// transposes the page's data first (WebGL 2 allows `transpose`).
    Matrix {
        /// 2 to 4.
        columns: u8,
        /// 2 to 4.
        rows: u8,
        /// A non-empty multiple of `columns * rows`, column after column.
        values: Vec<f32>,
    },
}

impl UniformValues {
    /// The number of values.
    pub fn len(&self) -> usize {
        match self {
            UniformValues::Float { values, .. } | UniformValues::Matrix { values, .. } => {
                values.len()
            }
            UniformValues::Int { values, .. } => values.len(),
            UniformValues::Uint { values, .. } => values.len(),
        }
    }

    /// True for no values.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// True if the components (1 to 4) or the matrix shape (2 to 4 columns
    /// and rows) are valid and the values are a non-empty multiple of one
    /// value: what the decoder accepts.
    pub(crate) fn shape_ok(&self) -> bool {
        let per_value = match self {
            UniformValues::Float { components, .. }
            | UniformValues::Int { components, .. }
            | UniformValues::Uint { components, .. } => {
                if !(1..=4).contains(components) {
                    return false;
                }
                usize::from(*components)
            }
            UniformValues::Matrix { columns, rows, .. } => {
                if !(2..=4).contains(columns) || !(2..=4).contains(rows) {
                    return false;
                }
                usize::from(*columns) * usize::from(*rows)
            }
        };
        !self.is_empty() && self.len().is_multiple_of(per_value)
    }
}

/// The unpack parameters of a pixel upload (OpenGL ES 3.0.6 Table 3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PixelStore {
    /// 1, 2, 4 or 8.
    pub alignment: u32,
    /// Groups per row; 0 for the width.
    pub row_length: u32,
    /// Rows per image; 0 for the height.
    pub image_height: u32,
    /// Groups skipped in each row.
    pub skip_pixels: u32,
    /// Rows skipped.
    pub skip_rows: u32,
    /// Images skipped.
    pub skip_images: u32,
}

impl PixelStore {
    /// Tight rows (alignment 1) and no skips.
    pub const TIGHT: PixelStore = PixelStore {
        alignment: 1,
        row_length: 0,
        image_height: 0,
        skip_pixels: 0,
        skip_rows: 0,
        skip_images: 0,
    };

    pub(crate) fn encode(&self, w: &mut Writer) {
        for value in [
            self.alignment,
            self.row_length,
            self.image_height,
            self.skip_pixels,
            self.skip_rows,
            self.skip_images,
        ] {
            w.u32(value);
        }
    }

    pub(crate) fn decode(r: &mut Reader<'_>) -> Result<PixelStore, Error> {
        let alignment = r.u32()?;
        if !matches!(alignment, 1 | 2 | 4 | 8) {
            return Err(Error::OutOfRange {
                what: "pixel alignment",
                value: u64::from(alignment),
            });
        }
        let max = i32::MAX as u32;
        Ok(PixelStore {
            alignment,
            row_length: r.u32_max("row length", max)?,
            image_height: r.u32_max("image height", max)?,
            skip_pixels: r.u32_max("skip pixels", max)?,
            skip_rows: r.u32_max("skip rows", max)?,
            skip_images: r.u32_max("skip images", max)?,
        })
    }
}

/// One OpenGL ES operation of a context (step 5a: the voxel page's calls
/// after the browser's validation).
///
/// The fields are the arguments of the named call, with the browser's ids
/// in the place of objects.
#[derive(Clone, Debug, PartialEq)]
pub enum Command<'a> {
    /// A command of ADR 0181 (`command/ext.rs`).
    Ext(ExtCommand<'a>),
    /// The following records are for this context.
    UseContext { context: u32 },
    /// `createBuffer` with the browser's id.
    CreateBuffer { buffer: u32 },
    /// `deleteBuffer`.
    DeleteBuffer { buffer: u32 },
    /// `createTexture`.
    CreateTexture { texture: u32 },
    /// `deleteTexture`.
    DeleteTexture { texture: u32 },
    /// `createFramebuffer`.
    CreateFramebuffer { framebuffer: u32 },
    /// `deleteFramebuffer`.
    DeleteFramebuffer { framebuffer: u32 },
    /// `createShader`.
    CreateShader { shader: u32, kind: ShaderKind },
    /// `deleteShader`.
    DeleteShader { shader: u32 },
    /// `createProgram`.
    CreateProgram { program: u32 },
    /// `deleteProgram`.
    DeleteProgram { program: u32 },
    /// `shaderSource` and `compileShader` with the checker's output (ADR
    /// 0061).
    CompileShader { shader: u32, source: Data<'a> },
    /// `attachShader`.
    AttachShader { program: u32, shader: u32 },
    /// `detachShader`.
    DetachShader { program: u32, shader: u32 },
    /// `linkProgram`; `uniforms` is the list of the active uniforms of the
    /// checker's reflection ([`encode_uniform_names`]), whose locations
    /// the GPU process resolves after the link.
    LinkProgram { program: u32, uniforms: Data<'a> },
    /// `useProgram`.
    UseProgram { program: Option<u32> },
    /// `uniform*` of the current program; `location` is the index of a
    /// uniform element of its list.
    Uniform {
        location: u32,
        values: UniformValues,
    },
    /// `bindBuffer`.
    BindBuffer {
        target: BufferTarget,
        buffer: Option<u32>,
    },
    /// `bufferData`.
    BufferData {
        target: BufferTarget,
        source: BufferSource<'a>,
        usage: BufferUsage,
    },
    /// `enableVertexAttribArray`.
    EnableVertexAttribArray { index: u32 },
    /// `disableVertexAttribArray`.
    DisableVertexAttribArray { index: u32 },
    /// `vertexAttribPointer`.
    VertexAttribPointer {
        index: u32,
        size: u8,
        kind: AttribType,
        normalized: bool,
        stride: u32,
        offset: u32,
    },
    /// `drawArrays`.
    DrawArrays {
        mode: DrawMode,
        first: u32,
        count: u32,
    },
    /// `drawElements`.
    DrawElements {
        mode: DrawMode,
        count: u32,
        kind: IndexType,
        offset: u32,
    },
    /// `enable`.
    Enable { capability: Capability },
    /// `disable`.
    Disable { capability: Capability },
    /// `blendFunc`.
    BlendFunc {
        source: BlendFactor,
        destination: BlendFactor,
    },
    /// `depthMask`.
    DepthMask { write: bool },
    /// `viewport`.
    Viewport {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    },
    /// `clear` (only the color, depth and stencil bits).
    Clear { mask: u32 },
    /// `activeTexture(TEXTURE0 + unit)`.
    ActiveTexture { unit: u32 },
    /// `bindTexture`.
    BindTexture {
        target: TextureTarget,
        texture: Option<u32>,
    },
    /// `texParameteri`.
    TexParameter {
        target: TextureTarget,
        parameter: TextureParameter,
        value: i32,
    },
    /// `texParameterf` of a level of detail (`TEXTURE_MIN_LOD`,
    /// `TEXTURE_MAX_LOD`) with a finite value; the browser records the
    /// other parameters as [`Command::TexParameter`].
    TexParameterFloat {
        target: TextureTarget,
        parameter: TextureParameter,
        value: f32,
    },
    /// `texStorage2D` (`TEXTURE_2D` or `TEXTURE_CUBE_MAP`).
    TexStorage2d {
        target: TextureTarget,
        levels: u32,
        format: SizedFormat,
        width: u32,
        height: u32,
    },
    /// `texStorage3D` (`TEXTURE_3D` or `TEXTURE_2D_ARRAY`).
    TexStorage3d {
        target: TextureTarget,
        levels: u32,
        format: SizedFormat,
        size: [u32; 3],
    },
    /// `texSubImage3D` (`TEXTURE_3D` or `TEXTURE_2D_ARRAY`).
    TexSubImage3d {
        target: TextureTarget,
        level: u32,
        offset: [u32; 3],
        size: [u32; 3],
        format: PixelFormat,
        kind: PixelType,
        store: PixelStore,
        pixels: Data<'a>,
    },
    /// `generateMipmap`.
    GenerateMipmap { target: TextureTarget },
    /// `bindFramebuffer`; `None` is the drawing buffer.
    BindFramebuffer {
        target: FramebufferTarget,
        framebuffer: Option<u32>,
    },
    /// `framebufferTexture2D`.
    FramebufferTexture2d {
        target: FramebufferTarget,
        attachment: Attachment,
        texture_target: TextureImageTarget,
        texture: Option<u32>,
        level: u32,
    },
    /// `drawBuffers` (at most [`MAX_DRAW_BUFFERS`]).
    DrawBuffers { buffers: Vec<ColorBuffer> },
    /// `readBuffer`.
    ReadBuffer { source: ColorBuffer },
    /// `clearColor`, as given (WebGL 2 keeps the values; Chromium,
    /// measured).
    ClearColor { color: [f32; 4] },
    /// `clearDepth`, in [0, 1].
    ClearDepth { depth: f32 },
    /// `clearStencil`.
    ClearStencil { value: i32 },
    /// `colorMask` of red, green, blue and alpha.
    ColorMask { mask: [bool; 4] },
    /// `depthFunc`.
    DepthFunc { func: CompareFunc },
    /// `depthRange`, both in [0, 1].
    DepthRange { near: f32, far: f32 },
    /// `cullFace`.
    CullFace { face: Face },
    /// `frontFace`.
    FrontFace { mode: FrontFace },
    /// `blendEquationSeparate` (`blendEquation` sets both).
    BlendEquation {
        rgb: BlendEquation,
        alpha: BlendEquation,
    },
    /// `blendFuncSeparate`.
    BlendFuncSeparate {
        source_rgb: BlendFactor,
        destination_rgb: BlendFactor,
        source_alpha: BlendFactor,
        destination_alpha: BlendFactor,
    },
    /// `blendColor`, as given.
    BlendColor { color: [f32; 4] },
    /// `stencilFuncSeparate` (`stencilFunc`: `FRONT_AND_BACK`).
    StencilFunc {
        face: Face,
        func: CompareFunc,
        reference: i32,
        mask: u32,
    },
    /// `stencilOpSeparate` (`stencilOp`: `FRONT_AND_BACK`).
    StencilOp {
        face: Face,
        fail: StencilAction,
        depth_fail: StencilAction,
        pass: StencilAction,
    },
    /// `stencilMaskSeparate` (`stencilMask`: `FRONT_AND_BACK`).
    StencilMask { face: Face, mask: u32 },
    /// `scissor`.
    Scissor {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    },
    /// `lineWidth`: above 0 (not NaN).
    LineWidth { width: f32 },
    /// `polygonOffset`.
    PolygonOffset { factor: f32, units: f32 },
    /// `sampleCoverage`, the value in [0, 1].
    SampleCoverage { value: f32, invert: bool },
    /// `hint`.
    Hint { target: HintTarget, mode: HintMode },
    /// `clearBuffer*`; `drawbuffer` is 0 for depth and stencil.
    ClearBuffer { drawbuffer: u32, value: ClearValue },
    /// `bufferSubData` of the buffer bound to `target`.
    BufferSubData {
        target: BufferTarget,
        offset: u64,
        data: Data<'a>,
    },
    /// `copyBufferSubData`.
    CopyBufferSubData {
        read: BufferTarget,
        write: BufferTarget,
        read_offset: u64,
        write_offset: u64,
        size: u64,
    },
    /// `vertexAttrib*` and `vertexAttribI4*`: the current value of a
    /// generic attribute.
    VertexAttrib { index: u32, value: Vec4Value },
    /// `vertexAttribIPointer` (an integer type).
    VertexAttribIPointer {
        index: u32,
        size: u8,
        kind: AttribType,
        stride: u32,
        offset: u32,
    },
    /// `vertexAttribDivisor`.
    VertexAttribDivisor { index: u32, divisor: u32 },
    /// `drawArraysInstanced`.
    DrawArraysInstanced {
        mode: DrawMode,
        first: u32,
        count: u32,
        instances: u32,
    },
    /// `drawElementsInstanced` (and `drawRangeElements`, whose range the
    /// browser checked, as one instance).
    DrawElementsInstanced {
        mode: DrawMode,
        count: u32,
        kind: IndexType,
        offset: u32,
        instances: u32,
    },
    /// `createVertexArray`.
    CreateVertexArray { vertex_array: u32 },
    /// `deleteVertexArray`.
    DeleteVertexArray { vertex_array: u32 },
    /// `bindVertexArray`; `None` is the default vertex array.
    BindVertexArray { vertex_array: Option<u32> },
    /// `texImage2D` and `texImage3D` (and the first half of
    /// `copyTexImage2D`): a new image of `size` (depth 1 for the 2D
    /// targets, whose `store` has no image height or image skips).
    /// `pixels: None` is an image of zeros, which the GPU process fills
    /// (WebGL 1 §5.14.8).
    TexImage {
        target: ImageTarget,
        level: u32,
        internal: InternalFormat,
        size: [u32; 3],
        format: PixelFormat,
        kind: PixelType,
        store: PixelStore,
        pixels: Option<Data<'a>>,
    },
    /// `texSubImage2D` (`TEXTURE_2D` or a cube map face; the `store` has no
    /// image height or image skips).
    TexSubImage2d {
        target: ImageTarget,
        level: u32,
        offset: [u32; 2],
        size: [u32; 2],
        format: PixelFormat,
        kind: PixelType,
        store: PixelStore,
        pixels: Data<'a>,
    },
    /// `copyTexSubImage2D` and `copyTexSubImage3D` of a rectangle that lies
    /// in the read framebuffer (the browser cuts it; WebGL 1 §5.14.6:
    /// pixels outside stay untouched).
    CopyTexSubImage {
        target: ImageTarget,
        level: u32,
        offset: [u32; 3],
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
    /// `createSampler`.
    CreateSampler { sampler: u32 },
    /// `deleteSampler`.
    DeleteSampler { sampler: u32 },
    /// `bindSampler`.
    BindSampler { unit: u32, sampler: Option<u32> },
    /// `samplerParameteri` (and `samplerParameterf` of a parameter that is
    /// not a level of detail).
    SamplerParameter {
        sampler: u32,
        parameter: TextureParameter,
        value: i32,
    },
    /// `samplerParameterf` of `TEXTURE_MIN_LOD` or `TEXTURE_MAX_LOD` with a
    /// finite value.
    SamplerParameterFloat {
        sampler: u32,
        parameter: TextureParameter,
        value: f32,
    },
    // ----- M23 step 5b3 -----
    /// `createRenderbuffer`.
    CreateRenderbuffer { renderbuffer: u32 },
    /// `deleteRenderbuffer`.
    DeleteRenderbuffer { renderbuffer: u32 },
    /// `renderbufferStorage` (`samples` 0) and
    /// `renderbufferStorageMultisample` of the named renderbuffer (the
    /// GPU process binds it for the call; the page's binding is the
    /// browser's). The GPU process clears the new image (WebGL 1 §4.1).
    RenderbufferStorage {
        renderbuffer: u32,
        samples: u32,
        format: RenderbufferFormat,
        width: u32,
        height: u32,
    },
    /// `framebufferRenderbuffer` (`renderbuffertarget` is `RENDERBUFFER`).
    FramebufferRenderbuffer {
        target: FramebufferTarget,
        attachment: Attachment,
        renderbuffer: Option<u32>,
    },
    /// `framebufferTextureLayer` of a 3D or 2D array texture.
    FramebufferTextureLayer {
        target: FramebufferTarget,
        attachment: Attachment,
        texture: Option<u32>,
        level: u32,
        layer: u32,
    },
    /// `blitFramebuffer`: the rectangles (x0, y0, x1, y1), the buffers of
    /// `mask` ([`CLEAR_BITS`]), `LINEAR` (color only) or `NEAREST`.
    BlitFramebuffer {
        source: [i32; 4],
        destination: [i32; 4],
        mask: u32,
        linear: bool,
    },
    /// `createQuery`.
    CreateQuery { query: u32 },
    /// `deleteQuery` (of a query that is not active: the browser ends an
    /// active one first).
    DeleteQuery { query: u32 },
    /// `beginQuery`.
    BeginQuery { target: QueryTarget, query: u32 },
    /// `endQuery`; `serial` names this end of the query in the results of
    /// the flush (`ToBrowser::QueryResults`).
    EndQuery { target: QueryTarget, serial: u32 },
    /// `bindBufferBase` (`range` `None`) and `bindBufferRange` (offset and
    /// size in bytes) of `UNIFORM_BUFFER`: the binding point `index` and
    /// the generic binding (ADR 0180).
    BindUniformBuffer {
        index: u32,
        buffer: Option<u32>,
        range: Option<(u64, u64)>,
    },
    /// `uniformBlockBinding` of a linked program; `block` is the emitted
    /// name of the block (`_bB`, `_bB[1]`), which the GPU process resolves
    /// with `glGetUniformBlockIndex`.
    UniformBlockBinding {
        program: u32,
        block: &'a str,
        binding: u32,
    },
    /// Primitive restart with the maximum of the index type as the restart
    /// index: on in a new context (WebGL 2 §5.18), off for a WebGL 1
    /// context, where the maximum is a vertex (ADR 0180 section 6).
    PrimitiveRestart { on: bool },
}

/// The operation numbers of the records.
mod op {
    pub(super) const USE_CONTEXT: u32 = 1;
    pub(super) const CREATE_BUFFER: u32 = 2;
    pub(super) const DELETE_BUFFER: u32 = 3;
    pub(super) const CREATE_TEXTURE: u32 = 4;
    pub(super) const DELETE_TEXTURE: u32 = 5;
    pub(super) const CREATE_FRAMEBUFFER: u32 = 6;
    pub(super) const DELETE_FRAMEBUFFER: u32 = 7;
    pub(super) const CREATE_SHADER: u32 = 8;
    pub(super) const DELETE_SHADER: u32 = 9;
    pub(super) const CREATE_PROGRAM: u32 = 10;
    pub(super) const DELETE_PROGRAM: u32 = 11;
    pub(super) const COMPILE_SHADER: u32 = 12;
    pub(super) const ATTACH_SHADER: u32 = 13;
    pub(super) const LINK_PROGRAM: u32 = 14;
    pub(super) const USE_PROGRAM: u32 = 15;
    pub(super) const UNIFORM: u32 = 16;
    pub(super) const BIND_BUFFER: u32 = 17;
    pub(super) const BUFFER_DATA: u32 = 18;
    pub(super) const ENABLE_VERTEX_ATTRIB_ARRAY: u32 = 19;
    pub(super) const DISABLE_VERTEX_ATTRIB_ARRAY: u32 = 20;
    pub(super) const VERTEX_ATTRIB_POINTER: u32 = 21;
    pub(super) const DRAW_ARRAYS: u32 = 22;
    pub(super) const DRAW_ELEMENTS: u32 = 23;
    pub(super) const ENABLE: u32 = 24;
    pub(super) const DISABLE: u32 = 25;
    pub(super) const BLEND_FUNC: u32 = 26;
    pub(super) const DEPTH_MASK: u32 = 27;
    pub(super) const VIEWPORT: u32 = 28;
    pub(super) const CLEAR: u32 = 29;
    pub(super) const ACTIVE_TEXTURE: u32 = 30;
    pub(super) const BIND_TEXTURE: u32 = 31;
    pub(super) const TEX_PARAMETER: u32 = 32;
    pub(super) const TEX_STORAGE_2D: u32 = 33;
    pub(super) const TEX_STORAGE_3D: u32 = 34;
    pub(super) const TEX_SUB_IMAGE_3D: u32 = 35;
    pub(super) const GENERATE_MIPMAP: u32 = 36;
    pub(super) const BIND_FRAMEBUFFER: u32 = 37;
    pub(super) const FRAMEBUFFER_TEXTURE_2D: u32 = 38;
    pub(super) const DRAW_BUFFERS: u32 = 39;
    pub(super) const READ_BUFFER: u32 = 40;
    pub(super) const DETACH_SHADER: u32 = 41;
    pub(super) const TEX_PARAMETER_FLOAT: u32 = 42;
    pub(super) const CLEAR_COLOR: u32 = 43;
    pub(super) const CLEAR_DEPTH: u32 = 44;
    pub(super) const CLEAR_STENCIL: u32 = 45;
    pub(super) const COLOR_MASK: u32 = 46;
    pub(super) const DEPTH_FUNC: u32 = 47;
    pub(super) const DEPTH_RANGE: u32 = 48;
    pub(super) const CULL_FACE: u32 = 49;
    pub(super) const FRONT_FACE: u32 = 50;
    pub(super) const BLEND_EQUATION: u32 = 51;
    pub(super) const BLEND_FUNC_SEPARATE: u32 = 52;
    pub(super) const BLEND_COLOR: u32 = 53;
    pub(super) const STENCIL_FUNC: u32 = 54;
    pub(super) const STENCIL_OP: u32 = 55;
    pub(super) const STENCIL_MASK: u32 = 56;
    pub(super) const SCISSOR: u32 = 57;
    pub(super) const LINE_WIDTH: u32 = 58;
    pub(super) const POLYGON_OFFSET: u32 = 59;
    pub(super) const SAMPLE_COVERAGE: u32 = 60;
    pub(super) const HINT: u32 = 61;
    pub(super) const CLEAR_BUFFER: u32 = 62;
    pub(super) const BUFFER_SUB_DATA: u32 = 63;
    pub(super) const COPY_BUFFER_SUB_DATA: u32 = 64;
    pub(super) const VERTEX_ATTRIB: u32 = 65;
    pub(super) const VERTEX_ATTRIB_I_POINTER: u32 = 66;
    pub(super) const VERTEX_ATTRIB_DIVISOR: u32 = 67;
    pub(super) const DRAW_ARRAYS_INSTANCED: u32 = 68;
    pub(super) const DRAW_ELEMENTS_INSTANCED: u32 = 69;
    pub(super) const CREATE_VERTEX_ARRAY: u32 = 70;
    pub(super) const DELETE_VERTEX_ARRAY: u32 = 71;
    pub(super) const BIND_VERTEX_ARRAY: u32 = 72;
    pub(super) const TEX_IMAGE: u32 = 73;
    pub(super) const TEX_SUB_IMAGE_2D: u32 = 74;
    pub(super) const COPY_TEX_SUB_IMAGE: u32 = 75;
    pub(super) const CREATE_SAMPLER: u32 = 76;
    pub(super) const DELETE_SAMPLER: u32 = 77;
    pub(super) const BIND_SAMPLER: u32 = 78;
    pub(super) const SAMPLER_PARAMETER: u32 = 79;
    pub(super) const SAMPLER_PARAMETER_FLOAT: u32 = 80;
    pub(super) const CREATE_RENDERBUFFER: u32 = 81;
    pub(super) const DELETE_RENDERBUFFER: u32 = 82;
    pub(super) const RENDERBUFFER_STORAGE: u32 = 83;
    pub(super) const FRAMEBUFFER_RENDERBUFFER: u32 = 84;
    pub(super) const FRAMEBUFFER_TEXTURE_LAYER: u32 = 85;
    pub(super) const BLIT_FRAMEBUFFER: u32 = 86;
    pub(super) const CREATE_QUERY: u32 = 87;
    pub(super) const DELETE_QUERY: u32 = 88;
    pub(super) const BEGIN_QUERY: u32 = 89;
    pub(super) const END_QUERY: u32 = 90;
    // Uniform buffers (ADR 0180). The numbers from 91 are free for other
    // records.
    pub(super) const BIND_UNIFORM_BUFFER: u32 = 120;
    pub(super) const UNIFORM_BLOCK_BINDING: u32 = 121;
    pub(super) const PRIMITIVE_RESTART: u32 = 122;
}

/// The largest `GLsizei` and `GLint` count.
const MAX_COUNT: u32 = i32::MAX as u32;

fn write_data(w: &mut Writer, data: &Data<'_>) {
    match data {
        Data::Inline(bytes) => {
            w.u8(0);
            w.bytes(bytes);
        }
        Data::Transfer { offset, len } => {
            w.u8(1);
            w.u64(*offset);
            w.u64(*len);
        }
    }
}

fn read_data<'a>(r: &mut Reader<'a>, transfer_len: u64) -> Result<Data<'a>, Error> {
    match r.u8()? {
        0 => Ok(Data::Inline(r.bytes("inline data", INLINE_DATA_MAX)?)),
        1 => {
            let (offset, len) = (r.u64()?, r.u64()?);
            match offset.checked_add(len) {
                Some(end) if end <= transfer_len => Ok(Data::Transfer { offset, len }),
                _ => Err(Error::OutsideArea {
                    offset,
                    len,
                    area: transfer_len,
                }),
            }
        }
        tag => Err(Error::BadEnum {
            what: "data tag",
            value: u32::from(tag),
        }),
    }
}

/// Data of at most `max` bytes (a shader source or a uniform list, which
/// the GPU process copies).
fn read_capped_data<'a>(
    r: &mut Reader<'a>,
    transfer_len: u64,
    what: &'static str,
    max: u64,
) -> Result<Data<'a>, Error> {
    let data = read_data(r, transfer_len)?;
    if data.len() > max {
        return Err(Error::TooLong {
            what,
            len: data.len(),
            max,
        });
    }
    Ok(data)
}

fn read_enum<T>(
    r: &mut Reader<'_>,
    what: &'static str,
    from: fn(u32) -> Option<T>,
) -> Result<T, Error> {
    let value = r.u32()?;
    from(value).ok_or(Error::BadEnum { what, value })
}

/// An id of an existing object.
fn read_id(r: &mut Reader<'_>, ids: &dyn Ids, kind: IdKind) -> Result<u32, Error> {
    let id = r.u32()?;
    if !ids.contains(kind, id) {
        return Err(Error::UnknownId { kind, id });
    }
    Ok(id)
}

/// An id of an existing object or 0 for none.
fn read_optional_id(r: &mut Reader<'_>, ids: &dyn Ids, kind: IdKind) -> Result<Option<u32>, Error> {
    let id = r.u32()?;
    if id == 0 {
        return Ok(None);
    }
    if !ids.contains(kind, id) {
        return Err(Error::UnknownId { kind, id });
    }
    Ok(Some(id))
}

/// The id of a new object: not 0 and not in use.
fn read_new_id(r: &mut Reader<'_>, ids: &dyn Ids, kind: IdKind) -> Result<u32, Error> {
    let id = r.u32()?;
    if id == 0 || ids.contains(kind, id) {
        return Err(Error::IdInUse { kind, id });
    }
    Ok(id)
}

fn read_texture_target(
    r: &mut Reader<'_>,
    allowed: &[TextureTarget],
) -> Result<TextureTarget, Error> {
    let target = read_enum(r, "texture target", TextureTarget::from_gl)?;
    if !allowed.contains(&target) {
        return Err(Error::BadEnum {
            what: "texture target",
            value: target.gl(),
        });
    }
    Ok(target)
}

fn write_uniform(w: &mut Writer, values: &UniformValues) {
    match values {
        UniformValues::Float { components, values } => {
            w.u8(0);
            w.u8(*components);
            w.u32(values.len() as u32);
            for v in values {
                w.u32(v.to_bits());
            }
        }
        UniformValues::Int { components, values } => {
            w.u8(1);
            w.u8(*components);
            w.u32(values.len() as u32);
            for v in values {
                w.i32(*v);
            }
        }
        UniformValues::Uint { components, values } => {
            w.u8(2);
            w.u8(*components);
            w.u32(values.len() as u32);
            for v in values {
                w.u32(*v);
            }
        }
        UniformValues::Matrix {
            columns,
            rows,
            values,
        } => {
            w.u8(3);
            // Shapes outside 2 to 4 never get here: `check_sizes` refuses them.
            w.u8(columns.wrapping_mul(16).wrapping_add(*rows));
            w.u32(values.len() as u32);
            for v in values {
                w.u32(v.to_bits());
            }
        }
    }
}

fn read_uniform(r: &mut Reader<'_>) -> Result<UniformValues, Error> {
    let kind = r.u8()?;
    let shape = r.u8()?;
    let count = r.u32_max("uniform values", MAX_UNIFORM_VALUES)?;
    // A matrix's shape is `columns * 16 + rows`, each 2 to 4; the other
    // kinds give their components (1 to 4).
    let (columns, rows) = (shape >> 4, shape & 15);
    let components = if kind == 3 {
        if (2..=4).contains(&columns) && (2..=4).contains(&rows) {
            columns * rows
        } else {
            0
        }
    } else if (1..=4).contains(&shape) {
        shape
    } else {
        0
    };
    if components == 0 || count == 0 || count % u32::from(components) != 0 {
        return Err(Error::OutOfRange {
            what: "uniform components",
            value: u64::from(count),
        });
    }
    // The count is checked against the bytes before anything is allocated.
    if (count as usize) * 4 > r.remaining() {
        return Err(Error::Truncated {
            needed: u64::from(count) * 4,
            available: r.remaining() as u64,
        });
    }
    match kind {
        0 => Ok(UniformValues::Float {
            components,
            values: (0..count).map(|_| r.f32()).collect::<Result<_, _>>()?,
        }),
        1 => Ok(UniformValues::Int {
            components,
            values: (0..count).map(|_| r.i32()).collect::<Result<_, _>>()?,
        }),
        2 => Ok(UniformValues::Uint {
            components,
            values: (0..count).map(|_| r.u32()).collect::<Result<_, _>>()?,
        }),
        3 => Ok(UniformValues::Matrix {
            columns,
            rows,
            values: (0..count).map(|_| r.f32()).collect::<Result<_, _>>()?,
        }),
        other => Err(Error::BadEnum {
            what: "uniform type",
            value: u32::from(other),
        }),
    }
}

fn write_vec4(w: &mut Writer, value: &Vec4Value) {
    match value {
        Vec4Value::Float(v) => {
            w.u8(0);
            for x in v {
                w.u32(x.to_bits());
            }
        }
        Vec4Value::Int(v) => {
            w.u8(1);
            for x in v {
                w.i32(*x);
            }
        }
        Vec4Value::Uint(v) => {
            w.u8(2);
            for x in v {
                w.u32(*x);
            }
        }
    }
}

fn read_vec4(r: &mut Reader<'_>) -> Result<Vec4Value, Error> {
    let tag = r.u8()?;
    let mut words = [0u32; 4];
    for word in &mut words {
        *word = r.u32()?;
    }
    match tag {
        0 => Ok(Vec4Value::Float(words.map(f32::from_bits))),
        1 => Ok(Vec4Value::Int(words.map(u32::cast_signed))),
        2 => Ok(Vec4Value::Uint(words)),
        other => Err(Error::BadEnum {
            what: "value type",
            value: u32::from(other),
        }),
    }
}

fn write_clear_value(w: &mut Writer, value: &ClearValue) {
    match value {
        ClearValue::Color(color) => {
            w.u8(0);
            write_vec4(w, color);
        }
        ClearValue::Depth(depth) => {
            w.u8(1);
            w.u32(depth.to_bits());
        }
        ClearValue::Stencil(stencil) => {
            w.u8(2);
            w.i32(*stencil);
        }
        ClearValue::DepthStencil { depth, stencil } => {
            w.u8(3);
            w.u32(depth.to_bits());
            w.i32(*stencil);
        }
    }
}

/// A `clearBuffer*` record: the buffer's draw buffer index is below
/// [`MAX_DRAW_BUFFERS`] for a color and 0 for depth and stencil (OpenGL
/// ES 3.0.6 §4.2.3).
fn read_clear_buffer<'a>(r: &mut Reader<'_>) -> Result<Command<'a>, Error> {
    let drawbuffer = r.u32()?;
    let value = match r.u8()? {
        0 => ClearValue::Color(read_vec4(r)?),
        1 => ClearValue::Depth(r.f32()?),
        2 => ClearValue::Stencil(r.i32()?),
        3 => ClearValue::DepthStencil {
            depth: r.f32()?,
            stencil: r.i32()?,
        },
        other => {
            return Err(Error::BadEnum {
                what: "clear buffer",
                value: u32::from(other),
            });
        }
    };
    let max = match value {
        ClearValue::Color(_) => MAX_DRAW_BUFFERS as u32 - 1,
        _ => 0,
    };
    if drawbuffer > max {
        return Err(Error::OutOfRange {
            what: "draw buffer",
            value: u64::from(drawbuffer),
        });
    }
    Ok(Command::ClearBuffer { drawbuffer, value })
}

/// A float in [0, 1] (not NaN).
fn read_unit(r: &mut Reader<'_>, what: &'static str) -> Result<f32, Error> {
    let value = r.f32()?;
    if !(0.0..=1.0).contains(&value) {
        return Err(Error::BadEnum {
            what,
            value: value.to_bits(),
        });
    }
    Ok(value)
}

fn read_floats<const N: usize>(r: &mut Reader<'_>) -> Result<[f32; N], Error> {
    let mut values = [0.0; N];
    for value in &mut values {
        *value = r.f32()?;
    }
    Ok(values)
}

/// A binding point of `UNIFORM_BUFFER` below
/// [`MAX_UNIFORM_BUFFER_BINDINGS`].
fn read_binding_point(r: &mut Reader<'_>) -> Result<u32, Error> {
    r.u32_max("uniform buffer binding", MAX_UNIFORM_BUFFER_BINDINGS - 1)
}

/// Decodes the records of the uniform buffers and of WebGL 1 (ADR 0180).
fn decode_uniform_buffers<'a>(
    op: u32,
    r: &mut Reader<'a>,
    ids: &dyn Ids,
) -> Result<Command<'a>, Error> {
    match op {
        op::BIND_UNIFORM_BUFFER => read_bind_uniform_buffer(r, ids),
        op::UNIFORM_BLOCK_BINDING => {
            let program = read_id(r, ids, IdKind::Program)?;
            let block = r.str("uniform block name", MAX_UNIFORM_NAME)?;
            if block.is_empty() || block.contains('\0') {
                return Err(Error::BadText("uniform block name"));
            }
            Ok(Command::UniformBlockBinding {
                program,
                block,
                binding: read_binding_point(r)?,
            })
        }
        op::PRIMITIVE_RESTART => Ok(Command::PrimitiveRestart { on: r.bool()? }),
        other => Err(Error::UnknownCommand(other)),
    }
}

/// The payload of [`Command::BindUniformBuffer`]. A range has a size
/// above 0 and an end that a `u64` holds; no buffer has no range.
fn read_bind_uniform_buffer<'a>(r: &mut Reader<'_>, ids: &dyn Ids) -> Result<Command<'a>, Error> {
    let index = read_binding_point(r)?;
    let buffer = read_optional_id(r, ids, IdKind::Buffer)?;
    let ranged = r.bool()?;
    let (offset, size) = (r.u64()?, r.u64()?);
    let range = match (ranged, buffer) {
        (false, _) if offset == 0 && size == 0 => None,
        (true, Some(_)) if size > 0 && offset.checked_add(size).is_some() => Some((offset, size)),
        _ => {
            return Err(Error::OutOfRange {
                what: "uniform buffer range",
                value: size,
            });
        }
    };
    Ok(Command::BindUniformBuffer {
        index,
        buffer,
        range,
    })
}

/// An attribute index below [`MAX_VERTEX_ATTRIBS`].
fn read_attrib_index(r: &mut Reader<'_>) -> Result<u32, Error> {
    r.u32_max("attribute index", MAX_VERTEX_ATTRIBS - 1)
}

/// A side of a texture: 1 to `max`.
fn read_side(r: &mut Reader<'_>, max: u32) -> Result<u32, Error> {
    let value = r.u32_max("texture size", max)?;
    if value == 0 {
        return Err(Error::OutOfRange {
            what: "texture size",
            value: 0,
        });
    }
    Ok(value)
}

impl Command<'_> {
    /// The operation number.
    fn op(&self) -> u32 {
        match self {
            Command::Ext(command) => command.op(),
            Command::UseContext { .. } => op::USE_CONTEXT,
            Command::CreateBuffer { .. } => op::CREATE_BUFFER,
            Command::DeleteBuffer { .. } => op::DELETE_BUFFER,
            Command::CreateTexture { .. } => op::CREATE_TEXTURE,
            Command::DeleteTexture { .. } => op::DELETE_TEXTURE,
            Command::CreateFramebuffer { .. } => op::CREATE_FRAMEBUFFER,
            Command::DeleteFramebuffer { .. } => op::DELETE_FRAMEBUFFER,
            Command::CreateShader { .. } => op::CREATE_SHADER,
            Command::DeleteShader { .. } => op::DELETE_SHADER,
            Command::CreateProgram { .. } => op::CREATE_PROGRAM,
            Command::DeleteProgram { .. } => op::DELETE_PROGRAM,
            Command::CompileShader { .. } => op::COMPILE_SHADER,
            Command::AttachShader { .. } => op::ATTACH_SHADER,
            Command::DetachShader { .. } => op::DETACH_SHADER,
            Command::LinkProgram { .. } => op::LINK_PROGRAM,
            Command::UseProgram { .. } => op::USE_PROGRAM,
            Command::Uniform { .. } => op::UNIFORM,
            Command::BindBuffer { .. } => op::BIND_BUFFER,
            Command::BufferData { .. } => op::BUFFER_DATA,
            Command::EnableVertexAttribArray { .. } => op::ENABLE_VERTEX_ATTRIB_ARRAY,
            Command::DisableVertexAttribArray { .. } => op::DISABLE_VERTEX_ATTRIB_ARRAY,
            Command::VertexAttribPointer { .. } => op::VERTEX_ATTRIB_POINTER,
            Command::DrawArrays { .. } => op::DRAW_ARRAYS,
            Command::DrawElements { .. } => op::DRAW_ELEMENTS,
            Command::Enable { .. } => op::ENABLE,
            Command::Disable { .. } => op::DISABLE,
            Command::BlendFunc { .. } => op::BLEND_FUNC,
            Command::DepthMask { .. } => op::DEPTH_MASK,
            Command::Viewport { .. } => op::VIEWPORT,
            Command::Clear { .. } => op::CLEAR,
            Command::ActiveTexture { .. } => op::ACTIVE_TEXTURE,
            Command::BindTexture { .. } => op::BIND_TEXTURE,
            Command::TexParameter { .. } => op::TEX_PARAMETER,
            Command::TexParameterFloat { .. } => op::TEX_PARAMETER_FLOAT,
            Command::TexStorage2d { .. } => op::TEX_STORAGE_2D,
            Command::TexStorage3d { .. } => op::TEX_STORAGE_3D,
            Command::TexSubImage3d { .. } => op::TEX_SUB_IMAGE_3D,
            Command::GenerateMipmap { .. } => op::GENERATE_MIPMAP,
            Command::BindFramebuffer { .. } => op::BIND_FRAMEBUFFER,
            Command::FramebufferTexture2d { .. } => op::FRAMEBUFFER_TEXTURE_2D,
            Command::DrawBuffers { .. } => op::DRAW_BUFFERS,
            Command::ReadBuffer { .. } => op::READ_BUFFER,
            Command::ClearColor { .. } => op::CLEAR_COLOR,
            Command::ClearDepth { .. } => op::CLEAR_DEPTH,
            Command::ClearStencil { .. } => op::CLEAR_STENCIL,
            Command::ColorMask { .. } => op::COLOR_MASK,
            Command::DepthFunc { .. } => op::DEPTH_FUNC,
            Command::DepthRange { .. } => op::DEPTH_RANGE,
            Command::CullFace { .. } => op::CULL_FACE,
            Command::FrontFace { .. } => op::FRONT_FACE,
            Command::BlendEquation { .. } => op::BLEND_EQUATION,
            Command::BlendFuncSeparate { .. } => op::BLEND_FUNC_SEPARATE,
            Command::BlendColor { .. } => op::BLEND_COLOR,
            Command::StencilFunc { .. } => op::STENCIL_FUNC,
            Command::StencilOp { .. } => op::STENCIL_OP,
            Command::StencilMask { .. } => op::STENCIL_MASK,
            Command::Scissor { .. } => op::SCISSOR,
            Command::LineWidth { .. } => op::LINE_WIDTH,
            Command::PolygonOffset { .. } => op::POLYGON_OFFSET,
            Command::SampleCoverage { .. } => op::SAMPLE_COVERAGE,
            Command::Hint { .. } => op::HINT,
            Command::ClearBuffer { .. } => op::CLEAR_BUFFER,
            Command::BufferSubData { .. } => op::BUFFER_SUB_DATA,
            Command::CopyBufferSubData { .. } => op::COPY_BUFFER_SUB_DATA,
            Command::VertexAttrib { .. } => op::VERTEX_ATTRIB,
            Command::VertexAttribIPointer { .. } => op::VERTEX_ATTRIB_I_POINTER,
            Command::VertexAttribDivisor { .. } => op::VERTEX_ATTRIB_DIVISOR,
            Command::DrawArraysInstanced { .. } => op::DRAW_ARRAYS_INSTANCED,
            Command::DrawElementsInstanced { .. } => op::DRAW_ELEMENTS_INSTANCED,
            Command::CreateVertexArray { .. } => op::CREATE_VERTEX_ARRAY,
            Command::DeleteVertexArray { .. } => op::DELETE_VERTEX_ARRAY,
            Command::BindVertexArray { .. } => op::BIND_VERTEX_ARRAY,
            Command::TexImage { .. } => op::TEX_IMAGE,
            Command::TexSubImage2d { .. } => op::TEX_SUB_IMAGE_2D,
            Command::CopyTexSubImage { .. } => op::COPY_TEX_SUB_IMAGE,
            Command::CreateSampler { .. } => op::CREATE_SAMPLER,
            Command::DeleteSampler { .. } => op::DELETE_SAMPLER,
            Command::BindSampler { .. } => op::BIND_SAMPLER,
            Command::SamplerParameter { .. } => op::SAMPLER_PARAMETER,
            Command::SamplerParameterFloat { .. } => op::SAMPLER_PARAMETER_FLOAT,
            Command::CreateRenderbuffer { .. } => op::CREATE_RENDERBUFFER,
            Command::DeleteRenderbuffer { .. } => op::DELETE_RENDERBUFFER,
            Command::RenderbufferStorage { .. } => op::RENDERBUFFER_STORAGE,
            Command::FramebufferRenderbuffer { .. } => op::FRAMEBUFFER_RENDERBUFFER,
            Command::FramebufferTextureLayer { .. } => op::FRAMEBUFFER_TEXTURE_LAYER,
            Command::BlitFramebuffer { .. } => op::BLIT_FRAMEBUFFER,
            Command::CreateQuery { .. } => op::CREATE_QUERY,
            Command::DeleteQuery { .. } => op::DELETE_QUERY,
            Command::BeginQuery { .. } => op::BEGIN_QUERY,
            Command::EndQuery { .. } => op::END_QUERY,
            Command::BindUniformBuffer { .. } => op::BIND_UNIFORM_BUFFER,
            Command::UniformBlockBinding { .. } => op::UNIFORM_BLOCK_BINDING,
            Command::PrimitiveRestart { .. } => op::PRIMITIVE_RESTART,
        }
    }

    /// The payload of the record.
    #[allow(clippy::too_many_lines, reason = "one arm per command")]
    fn encode_payload(&self, w: &mut Writer) {
        match self {
            Command::UseContext { context: id }
            | Command::CreateBuffer { buffer: id }
            | Command::DeleteBuffer { buffer: id }
            | Command::CreateTexture { texture: id }
            | Command::DeleteTexture { texture: id }
            | Command::CreateFramebuffer { framebuffer: id }
            | Command::DeleteFramebuffer { framebuffer: id }
            | Command::DeleteShader { shader: id }
            | Command::CreateProgram { program: id }
            | Command::DeleteProgram { program: id }
            | Command::EnableVertexAttribArray { index: id }
            | Command::DisableVertexAttribArray { index: id }
            | Command::ActiveTexture { unit: id }
            | Command::Clear { mask: id }
            | Command::CreateVertexArray { vertex_array: id }
            | Command::DeleteVertexArray { vertex_array: id } => w.u32(*id),
            Command::CreateShader { shader, kind } => {
                w.u32(*shader);
                w.u32(kind.gl());
            }
            Command::CompileShader {
                shader: id,
                source: data,
            }
            | Command::LinkProgram {
                program: id,
                uniforms: data,
            } => {
                w.u32(*id);
                write_data(w, data);
            }
            Command::AttachShader { program, shader }
            | Command::DetachShader { program, shader } => {
                w.u32(*program);
                w.u32(*shader);
            }
            Command::UseProgram { program } => w.u32(program.unwrap_or(0)),
            Command::Uniform { location, values } => {
                w.u32(*location);
                write_uniform(w, values);
            }
            Command::BindBuffer { target, buffer } => {
                w.u32(target.gl());
                w.u32(buffer.unwrap_or(0));
            }
            Command::BufferData {
                target,
                source,
                usage,
            } => {
                w.u32(target.gl());
                w.u32(usage.gl());
                match source {
                    BufferSource::Data(data) => {
                        w.u8(0);
                        write_data(w, data);
                    }
                    BufferSource::Zeroed(size) => {
                        w.u8(1);
                        w.u64(*size);
                    }
                }
            }
            Command::VertexAttribPointer {
                index,
                size,
                kind,
                normalized,
                stride,
                offset,
            } => {
                w.u32(*index);
                w.u8(*size);
                w.u32(kind.gl());
                w.bool(*normalized);
                w.u32(*stride);
                w.u32(*offset);
            }
            Command::DrawArrays { mode, first, count } => {
                w.u32(mode.gl());
                w.u32(*first);
                w.u32(*count);
            }
            Command::DrawElements {
                mode,
                count,
                kind,
                offset,
            } => {
                w.u32(mode.gl());
                w.u32(*count);
                w.u32(kind.gl());
                w.u32(*offset);
            }
            Command::Enable { capability } | Command::Disable { capability } => {
                w.u32(capability.gl());
            }
            Command::BlendFunc {
                source,
                destination,
            } => {
                w.u32(source.gl());
                w.u32(destination.gl());
            }
            Command::DepthMask { write } => w.bool(*write),
            Command::Viewport {
                x,
                y,
                width,
                height,
            } => {
                w.i32(*x);
                w.i32(*y);
                w.u32(*width);
                w.u32(*height);
            }
            Command::BindTexture { target, texture } => {
                w.u32(target.gl());
                w.u32(texture.unwrap_or(0));
            }
            Command::TexParameter {
                target,
                parameter,
                value,
            } => {
                w.u32(target.gl());
                w.u32(parameter.gl());
                w.i32(*value);
            }
            Command::TexParameterFloat {
                target,
                parameter,
                value,
            } => {
                w.u32(target.gl());
                w.u32(parameter.gl());
                w.u32(value.to_bits());
            }
            Command::TexStorage2d {
                target,
                levels,
                format,
                width,
                height,
            } => {
                w.u32(target.gl());
                w.u32(*levels);
                w.u32(format.gl());
                w.u32(*width);
                w.u32(*height);
            }
            Command::TexStorage3d {
                target,
                levels,
                format,
                size,
            } => {
                w.u32(target.gl());
                w.u32(*levels);
                w.u32(format.gl());
                for &v in size {
                    w.u32(v);
                }
            }
            Command::TexSubImage3d {
                target,
                level,
                offset,
                size,
                format,
                kind,
                store,
                pixels,
            } => {
                w.u32(target.gl());
                w.u32(*level);
                offset.iter().chain(size).for_each(|&v| w.u32(v));
                w.u32(format.gl());
                w.u32(kind.gl());
                store.encode(w);
                write_data(w, pixels);
            }
            Command::GenerateMipmap { target } => w.u32(target.gl()),
            Command::BindFramebuffer {
                target,
                framebuffer,
            } => {
                w.u32(target.gl());
                w.u32(framebuffer.unwrap_or(0));
            }
            Command::FramebufferTexture2d {
                target,
                attachment,
                texture_target,
                texture,
                level,
            } => {
                w.u32(target.gl());
                w.u32(attachment.gl());
                w.u32(texture_target.gl());
                w.u32(texture.unwrap_or(0));
                w.u32(*level);
            }
            Command::DrawBuffers { buffers } => {
                w.u32(buffers.len() as u32);
                for buffer in buffers {
                    w.u32(buffer.gl());
                }
            }
            Command::ReadBuffer { source } => w.u32(source.gl()),
            _ => self.encode_state(w),
        }
    }

    /// The payload of the records of step 5b1.
    #[allow(clippy::too_many_lines, reason = "one arm per command")]
    fn encode_state(&self, w: &mut Writer) {
        let floats =
            |w: &mut Writer, values: &[f32]| values.iter().for_each(|v| w.u32(v.to_bits()));
        match self {
            Command::ClearColor { color } | Command::BlendColor { color } => floats(w, color),
            Command::ClearDepth { depth: value } | Command::LineWidth { width: value } => {
                floats(w, &[*value]);
            }
            Command::ClearStencil { value } => w.i32(*value),
            Command::ColorMask { mask } => mask.iter().for_each(|m| w.bool(*m)),
            Command::DepthFunc { func } => w.u32(func.gl()),
            Command::DepthRange { near, far } => floats(w, &[*near, *far]),
            Command::PolygonOffset { factor, units } => floats(w, &[*factor, *units]),
            Command::CullFace { face } => w.u32(face.gl()),
            Command::FrontFace { mode } => w.u32(mode.gl()),
            Command::BlendEquation { rgb, alpha } => {
                w.u32(rgb.gl());
                w.u32(alpha.gl());
            }
            Command::BlendFuncSeparate {
                source_rgb,
                destination_rgb,
                source_alpha,
                destination_alpha,
            } => {
                for factor in [source_rgb, destination_rgb, source_alpha, destination_alpha] {
                    w.u32(factor.gl());
                }
            }
            Command::StencilFunc {
                face,
                func,
                reference,
                mask,
            } => {
                w.u32(face.gl());
                w.u32(func.gl());
                w.i32(*reference);
                w.u32(*mask);
            }
            Command::StencilOp {
                face,
                fail,
                depth_fail,
                pass,
            } => {
                w.u32(face.gl());
                for action in [fail, depth_fail, pass] {
                    w.u32(action.gl());
                }
            }
            Command::StencilMask { face, mask } => {
                w.u32(face.gl());
                w.u32(*mask);
            }
            Command::Scissor {
                x,
                y,
                width,
                height,
            } => {
                w.i32(*x);
                w.i32(*y);
                w.u32(*width);
                w.u32(*height);
            }
            Command::SampleCoverage { value, invert } => {
                floats(w, &[*value]);
                w.bool(*invert);
            }
            Command::Hint { target, mode } => {
                w.u32(target.gl());
                w.u32(mode.gl());
            }
            Command::ClearBuffer { drawbuffer, value } => {
                w.u32(*drawbuffer);
                write_clear_value(w, value);
            }
            Command::BufferSubData {
                target,
                offset,
                data,
            } => {
                w.u32(target.gl());
                w.u64(*offset);
                write_data(w, data);
            }
            Command::CopyBufferSubData {
                read,
                write,
                read_offset,
                write_offset,
                size,
            } => {
                w.u32(read.gl());
                w.u32(write.gl());
                w.u64(*read_offset);
                w.u64(*write_offset);
                w.u64(*size);
            }
            Command::VertexAttrib { index, value } => {
                w.u32(*index);
                write_vec4(w, value);
            }
            Command::VertexAttribIPointer {
                index,
                size,
                kind,
                stride,
                offset,
            } => {
                w.u32(*index);
                w.u8(*size);
                w.u32(kind.gl());
                w.u32(*stride);
                w.u32(*offset);
            }
            Command::VertexAttribDivisor { index, divisor } => {
                w.u32(*index);
                w.u32(*divisor);
            }
            Command::DrawArraysInstanced {
                mode,
                first,
                count,
                instances,
            } => {
                w.u32(mode.gl());
                w.u32(*first);
                w.u32(*count);
                w.u32(*instances);
            }
            Command::DrawElementsInstanced {
                mode,
                count,
                kind,
                offset,
                instances,
            } => {
                w.u32(mode.gl());
                w.u32(*count);
                w.u32(kind.gl());
                w.u32(*offset);
                w.u32(*instances);
            }
            Command::BindVertexArray { vertex_array } => w.u32(vertex_array.unwrap_or(0)),
            _ => self.encode_textures(w),
        }
    }

    /// The payload of the records of step 5b2 (textures and samplers).
    fn encode_textures(&self, w: &mut Writer) {
        match self {
            Command::TexImage {
                target,
                level,
                internal,
                size,
                format,
                kind,
                store,
                pixels,
            } => {
                w.u32(target.gl());
                w.u32(*level);
                w.u32(internal.gl());
                for &v in size {
                    w.u32(v);
                }
                w.u32(format.gl());
                w.u32(kind.gl());
                store.encode(w);
                match pixels {
                    None => w.u8(0),
                    Some(data) => {
                        w.u8(1);
                        write_data(w, data);
                    }
                }
            }
            Command::TexSubImage2d {
                target,
                level,
                offset,
                size,
                format,
                kind,
                store,
                pixels,
            } => {
                w.u32(target.gl());
                w.u32(*level);
                offset.iter().chain(size).for_each(|&v| w.u32(v));
                w.u32(format.gl());
                w.u32(kind.gl());
                store.encode(w);
                write_data(w, pixels);
            }
            Command::CopyTexSubImage {
                target,
                level,
                offset,
                x,
                y,
                width,
                height,
            } => {
                w.u32(target.gl());
                w.u32(*level);
                offset
                    .iter()
                    .chain([x, y, width, height])
                    .for_each(|&v| w.u32(v));
            }
            Command::CreateSampler { sampler } | Command::DeleteSampler { sampler } => {
                w.u32(*sampler);
            }
            Command::BindSampler { unit, sampler } => {
                w.u32(*unit);
                w.u32(sampler.unwrap_or(0));
            }
            Command::SamplerParameter {
                sampler,
                parameter,
                value,
            } => {
                w.u32(*sampler);
                w.u32(parameter.gl());
                w.i32(*value);
            }
            Command::SamplerParameterFloat {
                sampler,
                parameter,
                value,
            } => {
                w.u32(*sampler);
                w.u32(parameter.gl());
                w.u32(value.to_bits());
            }
            _ => self.encode_framebuffers(w),
        }
    }

    /// The payload of the records of step 5b3 (renderbuffers, layers,
    /// blits, queries).
    fn encode_framebuffers(&self, w: &mut Writer) {
        match self {
            Command::CreateRenderbuffer { renderbuffer: id }
            | Command::DeleteRenderbuffer { renderbuffer: id }
            | Command::CreateQuery { query: id }
            | Command::DeleteQuery { query: id } => w.u32(*id),
            Command::RenderbufferStorage {
                renderbuffer,
                samples,
                format,
                width,
                height,
            } => {
                for v in [*renderbuffer, *samples, format.gl(), *width, *height] {
                    w.u32(v);
                }
            }
            Command::FramebufferRenderbuffer {
                target,
                attachment,
                renderbuffer,
            } => {
                w.u32(target.gl());
                w.u32(attachment.gl());
                w.u32(renderbuffer.unwrap_or(0));
            }
            Command::FramebufferTextureLayer {
                target,
                attachment,
                texture,
                level,
                layer,
            } => {
                for v in [
                    target.gl(),
                    attachment.gl(),
                    texture.unwrap_or(0),
                    *level,
                    *layer,
                ] {
                    w.u32(v);
                }
            }
            Command::BlitFramebuffer {
                source,
                destination,
                mask,
                linear,
            } => {
                source.iter().chain(destination).for_each(|&v| w.i32(v));
                w.u32(*mask);
                w.bool(*linear);
            }
            Command::BeginQuery { target, query } => {
                w.u32(target.gl());
                w.u32(*query);
            }
            Command::EndQuery { target, serial } => {
                w.u32(target.gl());
                w.u32(*serial);
            }
            Command::BindUniformBuffer {
                index,
                buffer,
                range,
            } => {
                w.u32(*index);
                w.u32(buffer.unwrap_or(0));
                w.bool(range.is_some());
                let (offset, size) = range.unwrap_or((0, 0));
                w.u64(offset);
                w.u64(size);
            }
            Command::UniformBlockBinding {
                program,
                block,
                binding,
            } => {
                w.u32(*program);
                w.str(block);
                w.u32(*binding);
            }
            Command::PrimitiveRestart { on } => w.bool(*on),
            Command::Ext(command) => command.encode(w),
            _ => {}
        }
    }

    /// The size limits that the encoder checks (the decoder checks them
    /// again): inline data and lists.
    fn check_sizes(&self) -> Result<(), Error> {
        let inline = |data: &Data<'_>| match data {
            Data::Inline(bytes) if bytes.len() > INLINE_DATA_MAX => Err(Error::TooLong {
                what: "inline data",
                len: bytes.len() as u64,
                max: INLINE_DATA_MAX as u64,
            }),
            _ => Ok(()),
        };
        match self {
            Command::Ext(command) => command.data().map_or(Ok(()), inline),
            Command::CompileShader { source: data, .. }
            | Command::LinkProgram { uniforms: data, .. }
            | Command::TexSubImage3d { pixels: data, .. }
            | Command::TexSubImage2d { pixels: data, .. }
            | Command::TexImage {
                pixels: Some(data), ..
            }
            | Command::BufferSubData { data, .. }
            | Command::BufferData {
                source: BufferSource::Data(data),
                ..
            } => inline(data),
            Command::DrawBuffers { buffers } if buffers.len() > MAX_DRAW_BUFFERS => {
                Err(Error::TooLong {
                    what: "draw buffers",
                    len: buffers.len() as u64,
                    max: MAX_DRAW_BUFFERS as u64,
                })
            }
            Command::Uniform { values, .. } if values.len() > MAX_UNIFORM_VALUES as usize => {
                Err(Error::TooLong {
                    what: "uniform values",
                    len: values.len() as u64,
                    max: u64::from(MAX_UNIFORM_VALUES),
                })
            }
            Command::UniformBlockBinding { block, .. } if block.len() > MAX_UNIFORM_NAME => {
                Err(Error::TooLong {
                    what: "uniform block name",
                    len: block.len() as u64,
                    max: MAX_UNIFORM_NAME as u64,
                })
            }
            // The shape that the decoder checks.
            Command::Uniform { values, .. } if !values.shape_ok() => Err(Error::OutOfRange {
                what: "uniform components",
                value: values.len() as u64,
            }),
            _ => Ok(()),
        }
    }
}

/// Decodes the payload of a record of operation `op`.
#[allow(clippy::too_many_lines, reason = "one arm per command")]
fn decode_payload<'a>(
    op: u32,
    r: &mut Reader<'a>,
    ids: &dyn Ids,
    transfer_len: u64,
) -> Result<Command<'a>, Error> {
    use IdKind::{Buffer, Context, Framebuffer, Program, Shader, Texture, Uniform};
    if op >= ext::FIRST_OP {
        return ext::decode(op, r, ids, transfer_len).map(Command::Ext);
    }
    Ok(match op {
        op::USE_CONTEXT => Command::UseContext {
            context: read_id(r, ids, Context)?,
        },
        op::CREATE_BUFFER => Command::CreateBuffer {
            buffer: read_new_id(r, ids, Buffer)?,
        },
        op::DELETE_BUFFER => Command::DeleteBuffer {
            buffer: read_id(r, ids, Buffer)?,
        },
        op::CREATE_TEXTURE => Command::CreateTexture {
            texture: read_new_id(r, ids, Texture)?,
        },
        op::DELETE_TEXTURE => Command::DeleteTexture {
            texture: read_id(r, ids, Texture)?,
        },
        op::CREATE_FRAMEBUFFER => Command::CreateFramebuffer {
            framebuffer: read_new_id(r, ids, Framebuffer)?,
        },
        op::DELETE_FRAMEBUFFER => Command::DeleteFramebuffer {
            framebuffer: read_id(r, ids, Framebuffer)?,
        },
        op::CREATE_SHADER => Command::CreateShader {
            shader: read_new_id(r, ids, Shader)?,
            kind: read_enum(r, "shader type", ShaderKind::from_gl)?,
        },
        op::DELETE_SHADER => Command::DeleteShader {
            shader: read_id(r, ids, Shader)?,
        },
        op::CREATE_PROGRAM => Command::CreateProgram {
            program: read_new_id(r, ids, Program)?,
        },
        op::DELETE_PROGRAM => Command::DeleteProgram {
            program: read_id(r, ids, Program)?,
        },
        op::COMPILE_SHADER => Command::CompileShader {
            shader: read_id(r, ids, Shader)?,
            source: read_capped_data(r, transfer_len, "shader source", MAX_SHADER_SOURCE)?,
        },
        op::ATTACH_SHADER => Command::AttachShader {
            program: read_id(r, ids, Program)?,
            shader: read_id(r, ids, Shader)?,
        },
        op::DETACH_SHADER => Command::DetachShader {
            program: read_id(r, ids, Program)?,
            shader: read_id(r, ids, Shader)?,
        },
        op::LINK_PROGRAM => Command::LinkProgram {
            program: read_id(r, ids, Program)?,
            uniforms: read_capped_data(r, transfer_len, "uniform list", MAX_UNIFORM_LIST)?,
        },
        op::USE_PROGRAM => Command::UseProgram {
            program: read_optional_id(r, ids, Program)?,
        },
        op::UNIFORM => Command::Uniform {
            location: read_id(r, ids, Uniform)?,
            values: read_uniform(r)?,
        },
        op::BIND_BUFFER => Command::BindBuffer {
            target: read_enum(r, "buffer target", BufferTarget::from_gl)?,
            buffer: read_optional_id(r, ids, Buffer)?,
        },
        op::BUFFER_DATA => {
            let target = read_enum(r, "buffer target", BufferTarget::from_gl)?;
            let usage = read_enum(r, "buffer usage", BufferUsage::from_gl)?;
            let source = match r.u8()? {
                0 => BufferSource::Data(read_data(r, transfer_len)?),
                1 => {
                    let size = r.u64()?;
                    if size > u64::from(MAX_COUNT) {
                        return Err(Error::OutOfRange {
                            what: "buffer size",
                            value: size,
                        });
                    }
                    BufferSource::Zeroed(size)
                }
                tag => {
                    return Err(Error::BadEnum {
                        what: "buffer source",
                        value: u32::from(tag),
                    });
                }
            };
            Command::BufferData {
                target,
                source,
                usage,
            }
        }
        op::ENABLE_VERTEX_ATTRIB_ARRAY => Command::EnableVertexAttribArray {
            index: r.u32_max("attribute index", MAX_VERTEX_ATTRIBS - 1)?,
        },
        op::DISABLE_VERTEX_ATTRIB_ARRAY => Command::DisableVertexAttribArray {
            index: r.u32_max("attribute index", MAX_VERTEX_ATTRIBS - 1)?,
        },
        op::VERTEX_ATTRIB_POINTER => {
            let index = r.u32_max("attribute index", MAX_VERTEX_ATTRIBS - 1)?;
            let size = r.u8()?;
            let kind = read_enum(r, "attribute type", AttribType::from_gl)?;
            let packed = matches!(
                kind,
                AttribType::Int2101010Rev | AttribType::UnsignedInt2101010Rev
            );
            if !(1..=4).contains(&size) || (packed && size != 4) {
                return Err(Error::OutOfRange {
                    what: "attribute size",
                    value: u64::from(size),
                });
            }
            Command::VertexAttribPointer {
                index,
                size,
                kind,
                normalized: r.bool()?,
                stride: r.u32_max("stride", MAX_STRIDE)?,
                offset: r.u32_max("offset", MAX_COUNT)?,
            }
        }
        op::DRAW_ARRAYS => Command::DrawArrays {
            mode: read_enum(r, "draw mode", DrawMode::from_gl)?,
            first: r.u32_max("first", MAX_COUNT)?,
            count: r.u32_max("count", MAX_COUNT)?,
        },
        op::DRAW_ELEMENTS => Command::DrawElements {
            mode: read_enum(r, "draw mode", DrawMode::from_gl)?,
            count: r.u32_max("count", MAX_COUNT)?,
            kind: read_enum(r, "index type", IndexType::from_gl)?,
            offset: r.u32_max("offset", MAX_COUNT)?,
        },
        op::ENABLE => Command::Enable {
            capability: read_enum(r, "capability", Capability::from_gl)?,
        },
        op::DISABLE => Command::Disable {
            capability: read_enum(r, "capability", Capability::from_gl)?,
        },
        op::BLEND_FUNC => Command::BlendFunc {
            source: read_enum(r, "blend factor", BlendFactor::from_gl)?,
            destination: read_enum(r, "blend factor", BlendFactor::from_gl)?,
        },
        op::DEPTH_MASK => Command::DepthMask { write: r.bool()? },
        op::VIEWPORT => Command::Viewport {
            x: r.i32()?,
            y: r.i32()?,
            width: r.u32_max("viewport width", MAX_COUNT)?,
            height: r.u32_max("viewport height", MAX_COUNT)?,
        },
        op::CLEAR => {
            let mask = r.u32()?;
            if mask & !CLEAR_BITS != 0 {
                return Err(Error::BadEnum {
                    what: "clear mask",
                    value: mask,
                });
            }
            Command::Clear { mask }
        }
        op::ACTIVE_TEXTURE => Command::ActiveTexture {
            unit: r.u32_max("texture unit", MAX_TEXTURE_UNITS - 1)?,
        },
        op::BIND_TEXTURE => Command::BindTexture {
            target: read_enum(r, "texture target", TextureTarget::from_gl)?,
            texture: read_optional_id(r, ids, Texture)?,
        },
        op::TEX_PARAMETER => {
            let target = read_enum(r, "texture target", TextureTarget::from_gl)?;
            let parameter = read_enum(r, "texture parameter", TextureParameter::from_gl)?;
            let value = r.i32()?;
            if !parameter.allows(value) {
                return Err(Error::BadEnum {
                    what: "texture parameter value",
                    value: value as u32,
                });
            }
            Command::TexParameter {
                target,
                parameter,
                value,
            }
        }
        op::TEX_PARAMETER_FLOAT => {
            let target = read_enum(r, "texture target", TextureTarget::from_gl)?;
            let parameter = read_enum(r, "texture parameter", TextureParameter::from_gl)?;
            let value = r.f32()?;
            if !parameter.allows_float(value) {
                return Err(Error::BadEnum {
                    what: "texture parameter value",
                    value: value.to_bits(),
                });
            }
            Command::TexParameterFloat {
                target,
                parameter,
                value,
            }
        }
        op::TEX_STORAGE_2D => Command::TexStorage2d {
            target: read_texture_target(r, &[TextureTarget::Texture2d, TextureTarget::CubeMap])?,
            levels: read_side(r, MAX_LEVELS)?,
            format: read_enum(r, "internal format", SizedFormat::from_gl)?,
            width: read_side(r, MAX_TEXTURE_SIZE)?,
            height: read_side(r, MAX_TEXTURE_SIZE)?,
        },
        op::TEX_STORAGE_3D => {
            let target = read_texture_target(
                r,
                &[TextureTarget::Texture3d, TextureTarget::Texture2dArray],
            )?;
            let levels = read_side(r, MAX_LEVELS)?;
            let format = read_enum(r, "internal format", SizedFormat::from_gl)?;
            let side = if target == TextureTarget::Texture3d {
                MAX_3D_TEXTURE_SIZE
            } else {
                MAX_TEXTURE_SIZE
            };
            let size = [
                read_side(r, side)?,
                read_side(r, side)?,
                read_side(r, MAX_3D_TEXTURE_SIZE)?,
            ];
            Command::TexStorage3d {
                target,
                levels,
                format,
                size,
            }
        }
        op::TEX_SUB_IMAGE_3D => {
            let target = read_texture_target(
                r,
                &[TextureTarget::Texture3d, TextureTarget::Texture2dArray],
            )?;
            let level = r.u32_max("level", MAX_LEVELS - 1)?;
            let mut numbers = [0u32; 6];
            for (i, number) in numbers.iter_mut().enumerate() {
                let max = if i % 3 == 2 {
                    MAX_3D_TEXTURE_SIZE
                } else {
                    MAX_TEXTURE_SIZE
                };
                *number = r.u32_max("texture region", max)?;
            }
            Command::TexSubImage3d {
                target,
                level,
                offset: [numbers[0], numbers[1], numbers[2]],
                size: [numbers[3], numbers[4], numbers[5]],
                format: read_enum(r, "pixel format", PixelFormat::from_gl)?,
                kind: read_enum(r, "pixel type", PixelType::from_gl)?,
                store: PixelStore::decode(r)?,
                pixels: read_data(r, transfer_len)?,
            }
        }
        op::GENERATE_MIPMAP => Command::GenerateMipmap {
            target: read_enum(r, "texture target", TextureTarget::from_gl)?,
        },
        op::BIND_FRAMEBUFFER => Command::BindFramebuffer {
            target: read_enum(r, "framebuffer target", FramebufferTarget::from_gl)?,
            framebuffer: read_optional_id(r, ids, Framebuffer)?,
        },
        op::FRAMEBUFFER_TEXTURE_2D => Command::FramebufferTexture2d {
            target: read_enum(r, "framebuffer target", FramebufferTarget::from_gl)?,
            attachment: read_enum(r, "attachment", Attachment::from_gl)?,
            texture_target: read_enum(r, "texture image target", TextureImageTarget::from_gl)?,
            texture: read_optional_id(r, ids, Texture)?,
            level: r.u32_max("level", MAX_LEVELS - 1)?,
        },
        op::DRAW_BUFFERS => {
            let count = r.u32_max("draw buffers", MAX_DRAW_BUFFERS as u32)?;
            let buffers = (0..count)
                .map(|_| read_enum(r, "draw buffer", ColorBuffer::from_gl))
                .collect::<Result<_, _>>()?;
            Command::DrawBuffers { buffers }
        }
        op::READ_BUFFER => Command::ReadBuffer {
            source: read_enum(r, "read buffer", ColorBuffer::from_gl)?,
        },
        other => return decode_state(other, r, ids, transfer_len),
    })
}

/// Decodes the records of step 5b1.
#[allow(clippy::too_many_lines, reason = "one arm per command")]
fn decode_state<'a>(
    op: u32,
    r: &mut Reader<'a>,
    ids: &dyn Ids,
    transfer_len: u64,
) -> Result<Command<'a>, Error> {
    let face = |r: &mut Reader<'_>| read_enum(r, "face", Face::from_gl);
    let action = |r: &mut Reader<'_>| read_enum(r, "stencil action", StencilAction::from_gl);
    let factor = |r: &mut Reader<'_>| read_enum(r, "blend factor", BlendFactor::from_gl);
    let target = |r: &mut Reader<'_>| read_enum(r, "buffer target", BufferTarget::from_gl);
    let count = |r: &mut Reader<'_>, what| r.u32_max(what, MAX_COUNT);
    let offset = |r: &mut Reader<'_>, what| {
        let value = r.u64()?;
        if value > u64::from(MAX_COUNT) {
            return Err(Error::OutOfRange { what, value });
        }
        Ok(value)
    };
    Ok(match op {
        op::CLEAR_COLOR => Command::ClearColor {
            color: read_floats(r)?,
        },
        op::CLEAR_DEPTH => Command::ClearDepth {
            depth: read_unit(r, "clear depth")?,
        },
        op::CLEAR_STENCIL => Command::ClearStencil { value: r.i32()? },
        op::COLOR_MASK => Command::ColorMask {
            mask: [r.bool()?, r.bool()?, r.bool()?, r.bool()?],
        },
        op::DEPTH_FUNC => Command::DepthFunc {
            func: read_enum(r, "compare function", CompareFunc::from_gl)?,
        },
        op::DEPTH_RANGE => Command::DepthRange {
            near: read_unit(r, "depth range")?,
            far: read_unit(r, "depth range")?,
        },
        op::CULL_FACE => Command::CullFace { face: face(r)? },
        op::FRONT_FACE => Command::FrontFace {
            mode: read_enum(r, "front face", FrontFace::from_gl)?,
        },
        op::BLEND_EQUATION => Command::BlendEquation {
            rgb: read_enum(r, "blend equation", BlendEquation::from_gl)?,
            alpha: read_enum(r, "blend equation", BlendEquation::from_gl)?,
        },
        op::BLEND_FUNC_SEPARATE => Command::BlendFuncSeparate {
            source_rgb: factor(r)?,
            destination_rgb: factor(r)?,
            source_alpha: factor(r)?,
            destination_alpha: factor(r)?,
        },
        op::BLEND_COLOR => Command::BlendColor {
            color: read_floats(r)?,
        },
        op::STENCIL_FUNC => Command::StencilFunc {
            face: face(r)?,
            func: read_enum(r, "compare function", CompareFunc::from_gl)?,
            reference: r.i32()?,
            mask: r.u32()?,
        },
        op::STENCIL_OP => Command::StencilOp {
            face: face(r)?,
            fail: action(r)?,
            depth_fail: action(r)?,
            pass: action(r)?,
        },
        op::STENCIL_MASK => Command::StencilMask {
            face: face(r)?,
            mask: r.u32()?,
        },
        op::SCISSOR => Command::Scissor {
            x: r.i32()?,
            y: r.i32()?,
            width: count(r, "scissor width")?,
            height: count(r, "scissor height")?,
        },
        op::LINE_WIDTH => {
            let width = r.f32()?;
            // Not `width > 0.0` alone: NaN fails it too.
            if width.is_nan() || width <= 0.0 {
                return Err(Error::BadEnum {
                    what: "line width",
                    value: width.to_bits(),
                });
            }
            Command::LineWidth { width }
        }
        op::POLYGON_OFFSET => Command::PolygonOffset {
            factor: r.f32()?,
            units: r.f32()?,
        },
        op::SAMPLE_COVERAGE => Command::SampleCoverage {
            value: read_unit(r, "sample coverage")?,
            invert: r.bool()?,
        },
        op::HINT => Command::Hint {
            target: read_enum(r, "hint target", HintTarget::from_gl)?,
            mode: read_enum(r, "hint mode", HintMode::from_gl)?,
        },
        op::CLEAR_BUFFER => read_clear_buffer(r)?,
        op::BUFFER_SUB_DATA => Command::BufferSubData {
            target: target(r)?,
            offset: offset(r, "buffer offset")?,
            data: read_data(r, transfer_len)?,
        },
        op::COPY_BUFFER_SUB_DATA => Command::CopyBufferSubData {
            read: target(r)?,
            write: target(r)?,
            read_offset: offset(r, "read offset")?,
            write_offset: offset(r, "write offset")?,
            size: offset(r, "copy size")?,
        },
        op::VERTEX_ATTRIB => Command::VertexAttrib {
            index: read_attrib_index(r)?,
            value: read_vec4(r)?,
        },
        op::VERTEX_ATTRIB_I_POINTER => {
            let index = read_attrib_index(r)?;
            let size = r.u8()?;
            let kind = read_enum(r, "attribute type", AttribType::from_gl)?;
            if !kind.is_integer() {
                return Err(Error::BadEnum {
                    what: "integer attribute type",
                    value: kind.gl(),
                });
            }
            if !(1..=4).contains(&size) {
                return Err(Error::OutOfRange {
                    what: "attribute size",
                    value: u64::from(size),
                });
            }
            Command::VertexAttribIPointer {
                index,
                size,
                kind,
                stride: r.u32_max("stride", MAX_STRIDE)?,
                offset: count(r, "offset")?,
            }
        }
        op::VERTEX_ATTRIB_DIVISOR => Command::VertexAttribDivisor {
            index: read_attrib_index(r)?,
            divisor: r.u32()?,
        },
        op::DRAW_ARRAYS_INSTANCED => Command::DrawArraysInstanced {
            mode: read_enum(r, "draw mode", DrawMode::from_gl)?,
            first: count(r, "first")?,
            count: count(r, "count")?,
            instances: count(r, "instances")?,
        },
        op::DRAW_ELEMENTS_INSTANCED => Command::DrawElementsInstanced {
            mode: read_enum(r, "draw mode", DrawMode::from_gl)?,
            count: count(r, "count")?,
            kind: read_enum(r, "index type", IndexType::from_gl)?,
            offset: count(r, "offset")?,
            instances: count(r, "instances")?,
        },
        op::CREATE_VERTEX_ARRAY => Command::CreateVertexArray {
            vertex_array: read_new_id(r, ids, IdKind::VertexArray)?,
        },
        op::DELETE_VERTEX_ARRAY => Command::DeleteVertexArray {
            vertex_array: read_id(r, ids, IdKind::VertexArray)?,
        },
        op::BIND_VERTEX_ARRAY => Command::BindVertexArray {
            vertex_array: read_optional_id(r, ids, IdKind::VertexArray)?,
        },
        other => return decode_textures(other, r, ids, transfer_len),
    })
}

/// The largest sides of an image of `target`: width and height, depth.
fn image_limits(target: ImageTarget) -> ([u32; 2], u32) {
    match target {
        ImageTarget::Texture3d => ([MAX_3D_TEXTURE_SIZE; 2], MAX_3D_TEXTURE_SIZE),
        ImageTarget::Texture2dArray => ([MAX_TEXTURE_SIZE; 2], MAX_3D_TEXTURE_SIZE),
        _ => ([MAX_TEXTURE_SIZE; 2], 1),
    }
}

/// The unpack parameters of a record of a 2D target: no image height and
/// no image skips (OpenGL ES 3.0.6 §3.7.4 applies them to 3D images only).
fn read_store(r: &mut Reader<'_>, target: ImageTarget) -> Result<PixelStore, Error> {
    let store = PixelStore::decode(r)?;
    if !target.is_3d() && (store.image_height != 0 || store.skip_images != 0) {
        return Err(Error::OutOfRange {
            what: "image parameters of a 2D upload",
            value: u64::from(store.image_height.max(store.skip_images)),
        });
    }
    Ok(store)
}

/// A sampler parameter: the parameters of `texParameteri` without the
/// levels (OpenGL ES 3.0.6 Table 6.10).
fn read_sampler_parameter(r: &mut Reader<'_>) -> Result<TextureParameter, Error> {
    let parameter = read_enum(r, "sampler parameter", TextureParameter::from_gl)?;
    if matches!(
        parameter,
        TextureParameter::BaseLevel | TextureParameter::MaxLevel
    ) {
        return Err(Error::BadEnum {
            what: "sampler parameter",
            value: parameter.gl(),
        });
    }
    Ok(parameter)
}

/// Decodes the records of step 5b2 (textures and samplers).
#[allow(clippy::too_many_lines, reason = "one arm per command")]
fn decode_textures<'a>(
    op: u32,
    r: &mut Reader<'a>,
    ids: &dyn Ids,
    transfer_len: u64,
) -> Result<Command<'a>, Error> {
    let sampler = |r: &mut Reader<'_>| read_id(r, ids, IdKind::Sampler);
    let image_target = |r: &mut Reader<'_>| read_enum(r, "image target", ImageTarget::from_gl);
    let level = |r: &mut Reader<'_>| r.u32_max("level", MAX_LEVELS - 1);
    Ok(match op {
        op::TEX_IMAGE => {
            let target = image_target(r)?;
            let level = level(r)?;
            let internal = read_enum(r, "internal format", InternalFormat::from_gl)?;
            let (side, max_depth) = image_limits(target);
            let size = [
                r.u32_max("texture size", side[0])?,
                r.u32_max("texture size", side[1])?,
                r.u32_max("texture depth", max_depth)?,
            ];
            if !target.is_3d() && size[2] != 1 {
                return Err(Error::OutOfRange {
                    what: "depth of a 2D image",
                    value: u64::from(size[2]),
                });
            }
            let format = read_enum(r, "pixel format", PixelFormat::from_gl)?;
            let kind = read_enum(r, "pixel type", PixelType::from_gl)?;
            let store = read_store(r, target)?;
            let pixels = match r.u8()? {
                0 => None,
                1 => Some(read_data(r, transfer_len)?),
                tag => {
                    return Err(Error::BadEnum {
                        what: "image source",
                        value: u32::from(tag),
                    });
                }
            };
            Command::TexImage {
                target,
                level,
                internal,
                size,
                format,
                kind,
                store,
                pixels,
            }
        }
        op::TEX_SUB_IMAGE_2D => {
            let target = image_target(r)?;
            if target.is_3d() {
                return Err(Error::BadEnum {
                    what: "image target",
                    value: target.gl(),
                });
            }
            let level = level(r)?;
            let mut numbers = [0u32; 4];
            for number in &mut numbers {
                *number = r.u32_max("texture region", MAX_TEXTURE_SIZE)?;
            }
            Command::TexSubImage2d {
                target,
                level,
                offset: [numbers[0], numbers[1]],
                size: [numbers[2], numbers[3]],
                format: read_enum(r, "pixel format", PixelFormat::from_gl)?,
                kind: read_enum(r, "pixel type", PixelType::from_gl)?,
                store: read_store(r, target)?,
                pixels: read_data(r, transfer_len)?,
            }
        }
        op::COPY_TEX_SUB_IMAGE => {
            let target = image_target(r)?;
            let level = level(r)?;
            let (side, max_depth) = image_limits(target);
            let offset = [
                r.u32_max("texture offset", side[0])?,
                r.u32_max("texture offset", side[1])?,
                r.u32_max("texture offset", max_depth.saturating_sub(1))?,
            ];
            Command::CopyTexSubImage {
                target,
                level,
                offset,
                x: r.u32_max("copy x", MAX_COUNT)?,
                y: r.u32_max("copy y", MAX_COUNT)?,
                width: r.u32_max("copy width", side[0])?,
                height: r.u32_max("copy height", side[1])?,
            }
        }
        op::CREATE_SAMPLER => Command::CreateSampler {
            sampler: read_new_id(r, ids, IdKind::Sampler)?,
        },
        op::DELETE_SAMPLER => Command::DeleteSampler {
            sampler: sampler(r)?,
        },
        op::BIND_SAMPLER => Command::BindSampler {
            unit: r.u32_max("texture unit", MAX_TEXTURE_UNITS - 1)?,
            sampler: read_optional_id(r, ids, IdKind::Sampler)?,
        },
        op::SAMPLER_PARAMETER => {
            let sampler = sampler(r)?;
            let parameter = read_sampler_parameter(r)?;
            let value = r.i32()?;
            if !parameter.allows(value) {
                return Err(Error::BadEnum {
                    what: "sampler parameter value",
                    value: value.cast_unsigned(),
                });
            }
            Command::SamplerParameter {
                sampler,
                parameter,
                value,
            }
        }
        op::SAMPLER_PARAMETER_FLOAT => {
            let sampler = sampler(r)?;
            let parameter = read_sampler_parameter(r)?;
            let value = r.f32()?;
            if !parameter.allows_float(value) {
                return Err(Error::BadEnum {
                    what: "sampler parameter value",
                    value: value.to_bits(),
                });
            }
            Command::SamplerParameterFloat {
                sampler,
                parameter,
                value,
            }
        }
        other => return decode_framebuffers(other, r, ids),
    })
}

/// A rectangle of a blit: x0, y0, x1, y1 whose spans fit an `i32` (WebGL 2
/// §5.14.6: the browser gives `INVALID_VALUE` for others).
fn read_rectangle(r: &mut Reader<'_>) -> Result<[i32; 4], Error> {
    let rect = [r.i32()?, r.i32()?, r.i32()?, r.i32()?];
    for (a, b) in [(rect[0], rect[2]), (rect[1], rect[3])] {
        let span = (i64::from(b) - i64::from(a)).unsigned_abs();
        if span > i32::MAX as u64 {
            return Err(Error::OutOfRange {
                what: "blit rectangle",
                value: span,
            });
        }
    }
    Ok(rect)
}

/// Decodes the records of step 5b3 (renderbuffers, layers, blits,
/// queries).
fn decode_framebuffers<'a>(
    op: u32,
    r: &mut Reader<'a>,
    ids: &dyn Ids,
) -> Result<Command<'a>, Error> {
    let framebuffer_target =
        |r: &mut Reader<'_>| read_enum(r, "framebuffer target", FramebufferTarget::from_gl);
    let attachment = |r: &mut Reader<'_>| read_enum(r, "attachment", Attachment::from_gl);
    let query_target = |r: &mut Reader<'_>| read_enum(r, "query target", QueryTarget::from_gl);
    Ok(match op {
        op::CREATE_RENDERBUFFER => Command::CreateRenderbuffer {
            renderbuffer: read_new_id(r, ids, IdKind::Renderbuffer)?,
        },
        op::DELETE_RENDERBUFFER => Command::DeleteRenderbuffer {
            renderbuffer: read_id(r, ids, IdKind::Renderbuffer)?,
        },
        op::RENDERBUFFER_STORAGE => {
            let renderbuffer = read_id(r, ids, IdKind::Renderbuffer)?;
            let samples = r.u32_max("samples", MAX_SAMPLES)?;
            let format = read_enum(r, "renderbuffer format", RenderbufferFormat::from_gl)?;
            if samples > 0 && format.integer().is_some() {
                return Err(Error::OutOfRange {
                    what: "samples of an integer renderbuffer",
                    value: u64::from(samples),
                });
            }
            Command::RenderbufferStorage {
                renderbuffer,
                samples,
                format,
                width: r.u32_max("renderbuffer width", MAX_TEXTURE_SIZE)?,
                height: r.u32_max("renderbuffer height", MAX_TEXTURE_SIZE)?,
            }
        }
        op::FRAMEBUFFER_RENDERBUFFER => Command::FramebufferRenderbuffer {
            target: framebuffer_target(r)?,
            attachment: attachment(r)?,
            renderbuffer: read_optional_id(r, ids, IdKind::Renderbuffer)?,
        },
        op::FRAMEBUFFER_TEXTURE_LAYER => Command::FramebufferTextureLayer {
            target: framebuffer_target(r)?,
            attachment: attachment(r)?,
            texture: read_optional_id(r, ids, IdKind::Texture)?,
            level: r.u32_max("level", MAX_LEVELS - 1)?,
            layer: r.u32_max("layer", MAX_3D_TEXTURE_SIZE - 1)?,
        },
        op::BLIT_FRAMEBUFFER => {
            let source = read_rectangle(r)?;
            let destination = read_rectangle(r)?;
            let mask = r.u32()?;
            let linear = r.bool()?;
            // `LINEAR` blits color only (OpenGL ES 3.0.6 §4.3.3).
            if mask & !CLEAR_BITS != 0 || (linear && mask & !0x4000 != 0) {
                return Err(Error::OutOfRange {
                    what: "blit mask",
                    value: u64::from(mask),
                });
            }
            Command::BlitFramebuffer {
                source,
                destination,
                mask,
                linear,
            }
        }
        op::CREATE_QUERY => Command::CreateQuery {
            query: read_new_id(r, ids, IdKind::Query)?,
        },
        op::DELETE_QUERY => Command::DeleteQuery {
            query: read_id(r, ids, IdKind::Query)?,
        },
        op::BEGIN_QUERY => Command::BeginQuery {
            target: query_target(r)?,
            query: read_id(r, ids, IdKind::Query)?,
        },
        op::END_QUERY => Command::EndQuery {
            target: query_target(r)?,
            serial: r.u32()?,
        },
        other => return decode_uniform_buffers(other, r, ids),
    })
}

/// The browser's side: appends records to a command buffer of a fixed
/// capacity.
#[derive(Debug)]
pub struct Encoder {
    writer: Writer,
    capacity: usize,
}

impl Encoder {
    /// An empty buffer that holds at most `capacity` bytes.
    pub fn new(capacity: usize) -> Encoder {
        Encoder {
            writer: Writer::default(),
            capacity,
        }
    }

    /// Appends the record of `command`. [`Error::Full`] if it does not fit
    /// (the buffer is unchanged: the browser flushes and pushes again); an
    /// error for inline data or lists over the protocol's sizes.
    pub fn push(&mut self, command: &Command<'_>) -> Result<(), Error> {
        command.check_sizes()?;
        let start = self.writer.bytes.len();
        self.writer.u32(command.op());
        self.writer.u32(0);
        command.encode_payload(&mut self.writer);
        let end = self.writer.bytes.len();
        if end > self.capacity {
            self.writer.bytes.truncate(start);
            return Err(Error::Full);
        }
        let len = (end - start - 8) as u32;
        self.writer.bytes[start + 4..start + 8].copy_from_slice(&len.to_le_bytes());
        Ok(())
    }

    /// The records so far.
    pub fn bytes(&self) -> &[u8] {
        &self.writer.bytes
    }

    /// True if no record was pushed since the last clear.
    pub fn is_empty(&self) -> bool {
        self.writer.bytes.is_empty()
    }

    /// Removes all records (after a flush).
    pub fn clear(&mut self) {
        self.writer.bytes.clear();
    }

    /// Removes the records after the first `len` bytes (a length that
    /// [`Encoder::bytes`] had before a push).
    pub(crate) fn truncate(&mut self, len: usize) {
        self.writer.bytes.truncate(len);
    }
}

/// The GPU process's side: reads the records of a flushed buffer, one at a
/// time, with the checks of the module docs. After an error it gives
/// nothing more.
#[derive(Debug)]
pub struct Decoder<'a> {
    reader: Reader<'a>,
    transfer_len: u64,
    failed: bool,
}

impl<'a> Decoder<'a> {
    /// A decoder of `bytes` (a private copy of the flushed range); data in
    /// the transfer area must lie within its first `transfer_len` bytes (0
    /// without an area).
    pub fn new(bytes: &'a [u8], transfer_len: u64) -> Decoder<'a> {
        Decoder {
            reader: Reader::new(bytes),
            transfer_len,
            failed: false,
        }
    }

    /// The next record, checked against `ids` as they are now; `None` at
    /// the end and after an error.
    pub fn next(&mut self, ids: &dyn Ids) -> Option<Result<Command<'a>, Error>> {
        if self.failed || self.reader.remaining() == 0 {
            return None;
        }
        let result = self.decode_record(ids);
        self.failed = result.is_err();
        Some(result)
    }

    fn decode_record(&mut self, ids: &dyn Ids) -> Result<Command<'a>, Error> {
        let op = self.reader.u32()?;
        let len = self.reader.u32()? as usize;
        let mut payload = Reader::new(self.reader.take(len)?);
        let command = decode_payload(op, &mut payload, ids, self.transfer_len)?;
        payload.finish()?;
        Ok(command)
    }
}

/// A uniform of a program's list: its emitted name and its array size (1
/// for a uniform that is not an array). The GPU process resolves `name`
/// for size 1, else `name[i]` for each element, with the `[0]` of the
/// reflected name removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UniformName {
    /// The name as the driver knows it (the checker's emitted name).
    pub name: String,
    /// The number of elements, 1 to [`MAX_UNIFORM_VALUES`].
    pub size: u32,
}

/// The bytes of a uniform list for [`Command::LinkProgram`].
pub fn encode_uniform_names(names: &[UniformName]) -> Vec<u8> {
    let mut w = Writer::default();
    w.u32(names.len() as u32);
    for uniform in names {
        w.str(&uniform.name);
        w.u32(uniform.size);
    }
    w.bytes
}

/// Reads a uniform list (from the record or the transfer area) with
/// checks: the count, each name's length, UTF-8 without NUL, the sizes and
/// their sum ([`MAX_UNIFORM_ELEMENTS`]).
pub fn decode_uniform_names(bytes: &[u8]) -> Result<Vec<UniformName>, Error> {
    let mut r = Reader::new(bytes);
    let count = r.u32_max("uniform count", MAX_UNIFORMS)?;
    let mut names = Vec::new();
    let mut elements: u64 = 0;
    for _ in 0..count {
        let name = r.str("uniform name", MAX_UNIFORM_NAME)?;
        if name.is_empty() || name.contains('\0') {
            return Err(Error::BadText("uniform name"));
        }
        let size = r.u32_max("uniform size", MAX_UNIFORM_VALUES)?;
        elements += u64::from(size);
        if size == 0 || elements > MAX_UNIFORM_ELEMENTS {
            return Err(Error::OutOfRange {
                what: "uniform size",
                value: u64::from(size),
            });
        }
        names.push(UniformName {
            name: name.to_owned(),
            size,
        });
    }
    r.finish()?;
    Ok(names)
}
