//! The command records of a command buffer (ADR 0060 section 3): one
//! record per OpenGL ES operation that the GPU process runs,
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
    Attachment, AttribType, BlendEquation, BlendFactor, BufferTarget, BufferUsage, Capability,
    ColorBuffer, CompareFunc, DrawMode, Face, FramebufferTarget, FrontFace, HintMode, HintTarget,
    ImageTarget, IndexType, InternalFormat, PixelFormat, PixelType, QueryTarget,
    RenderbufferFormat, ShaderKind, SizedFormat, StencilAction, TextureImageTarget,
    TextureParameter, TextureTarget,
};
use crate::wire::{Reader, Writer};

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
pub(crate) const MAX_LEVELS: u32 = 15;
/// The largest stride of `vertexAttribPointer` (WebGL 1 §6.9).
pub const MAX_STRIDE: u32 = 255;
/// The most values of one `uniform*` record.
pub(crate) const MAX_UNIFORM_VALUES: u32 = 16384;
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
pub(crate) const MAX_SHADER_SOURCE: u64 = 16 << 20;
/// The most samples of a renderbuffer that the protocol allows (the GPU
/// process checks the driver's own `MAX_SAMPLES`).
pub const MAX_SAMPLES: u32 = 16;
/// The protocol's cap of the binding points of `UNIFORM_BUFFER` (the GPU
/// process checks the driver's own `MAX_UNIFORM_BUFFER_BINDINGS`).
pub(crate) const MAX_UNIFORM_BUFFER_BINDINGS: u32 = 256;
/// The longest uniform list of a record: [`MAX_UNIFORMS`] names of
/// [`MAX_UNIFORM_NAME`] bytes with their lengths and sizes.
pub(crate) const MAX_UNIFORM_LIST: u64 = 4 + MAX_UNIFORMS as u64 * (8 + MAX_UNIFORM_NAME as u64);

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

/// One OpenGL ES operation of a context (the calls of a WebGL 2 page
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
    // ----- renderbuffers, layers, blits, queries -----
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

mod decode;
mod encode;
mod ext;
mod feedback;

pub use decode::{Decoder, decode_uniform_names};
pub use encode::{Encoder, encode_uniform_names};
pub use ext::{DRAWING_FORMATS, ExtCommand};
pub use feedback::{
    FeedbackCommand, MAX_FEEDBACK_BUFFERS, MAX_FEEDBACK_NAME, decode_varying_names,
    encode_varying_names,
};
