//! The command and message codecs (ADR 0060 section 11): every command and
//! message round-trips, and hostile input (lengths past the end, offsets
//! past the area, unknown kinds, ids that do not exist, enums outside the
//! set, ...) gives its error, never a panic. Table-driven, not fuzzing.

use std::collections::HashSet;

use swb_gpu_ipc::{
    Area, Attachment, AttribType, BlendEquation, BlendFactor, BufferSource, BufferTarget,
    BufferUsage, Capability, ClearValue, ColorBuffer, Command, CompareFunc, ContextAttributes,
    Data, Decoder, DrawMode, Encoder, Error, ErrorCode, Extension, ExtensionSet, Face,
    FormatSamples, FramebufferTarget, FrontFace, HintMode, HintTarget, IdKind, Ids, ImageTarget,
    IndexType, InternalFormat, Limit, LimitValues, LossReason, Message, PixelFormat, PixelStore,
    PixelType, Precision, QueryResult, QueryTarget, ReadRequest, Ready, RenderbufferFormat,
    ShaderKind, SizedFormat, StencilAction, TextureImageTarget, TextureParameter, TextureTarget,
    ToBrowser, ToGpu, UniformName, UniformValues, UnsizedFormat, Vec4Value, decode_uniform_names,
    encode_uniform_names,
};

/// The ids of a test: a set that the commands change as the GPU process
/// would (creates add, deletes remove).
#[derive(Default)]
struct Table(HashSet<(IdKind, u32)>);

impl Ids for Table {
    fn contains(&self, kind: IdKind, id: u32) -> bool {
        self.0.contains(&(kind, id))
    }
}

impl Table {
    fn with(entries: &[(IdKind, u32)]) -> Table {
        Table(entries.iter().copied().collect())
    }

    fn apply(&mut self, command: &Command<'_>) {
        let created = match command {
            Command::CreateBuffer { buffer } => Some((IdKind::Buffer, *buffer)),
            Command::CreateTexture { texture } => Some((IdKind::Texture, *texture)),
            Command::CreateFramebuffer { framebuffer } => Some((IdKind::Framebuffer, *framebuffer)),
            Command::CreateShader { shader, .. } => Some((IdKind::Shader, *shader)),
            Command::CreateProgram { program } => Some((IdKind::Program, *program)),
            Command::CreateVertexArray { vertex_array } => {
                Some((IdKind::VertexArray, *vertex_array))
            }
            Command::CreateSampler { sampler } => Some((IdKind::Sampler, *sampler)),
            Command::CreateRenderbuffer { renderbuffer } => {
                Some((IdKind::Renderbuffer, *renderbuffer))
            }
            Command::CreateQuery { query } => Some((IdKind::Query, *query)),
            _ => None,
        };
        if let Some(entry) = created {
            self.0.insert(entry);
        }
        let deleted = match command {
            Command::DeleteBuffer { buffer } => Some((IdKind::Buffer, *buffer)),
            Command::DeleteShader { shader } => Some((IdKind::Shader, *shader)),
            Command::DeleteVertexArray { vertex_array } => {
                Some((IdKind::VertexArray, *vertex_array))
            }
            Command::DeleteSampler { sampler } => Some((IdKind::Sampler, *sampler)),
            Command::DeleteRenderbuffer { renderbuffer } => {
                Some((IdKind::Renderbuffer, *renderbuffer))
            }
            Command::DeleteQuery { query } => Some((IdKind::Query, *query)),
            _ => None,
        };
        if let Some(entry) = deleted {
            self.0.remove(&entry);
        }
    }
}

const PIXELS: [u8; 16] = [7; 16];

/// The check of a hostile case's error.
type Matcher = fn(&Error) -> bool;

/// One of each command, in an order whose ids exist when used.
#[allow(clippy::too_many_lines, reason = "one entry per command")]
fn all_commands() -> Vec<Command<'static>> {
    let store = PixelStore {
        alignment: 4,
        row_length: 6,
        image_height: 7,
        skip_pixels: 1,
        skip_rows: 2,
        skip_images: 1,
    };
    vec![
        Command::UseContext { context: 1 },
        Command::CreateBuffer { buffer: 1 },
        Command::CreateTexture { texture: 2 },
        Command::CreateFramebuffer { framebuffer: 3 },
        Command::CreateShader {
            shader: 4,
            kind: ShaderKind::Vertex,
        },
        Command::CreateProgram { program: 5 },
        Command::CompileShader {
            shader: 4,
            source: Data::Inline(b"#version 300 es\n"),
        },
        Command::AttachShader {
            program: 5,
            shader: 4,
        },
        Command::LinkProgram {
            program: 5,
            uniforms: Data::Transfer {
                offset: 8,
                len: 100,
            },
        },
        Command::DetachShader {
            program: 5,
            shader: 4,
        },
        Command::UseProgram { program: Some(5) },
        Command::UseProgram { program: None },
        Command::Uniform {
            location: 0,
            values: UniformValues::Float {
                components: 3,
                values: vec![1.0, -2.5, 3.0],
            },
        },
        Command::Uniform {
            location: 1,
            values: UniformValues::Int {
                components: 1,
                values: vec![7],
            },
        },
        Command::Uniform {
            location: 1,
            values: UniformValues::Uint {
                components: 2,
                values: vec![7, u32::MAX],
            },
        },
        Command::Uniform {
            location: 0,
            values: UniformValues::Matrix {
                columns: 3,
                rows: 2,
                values: vec![
                    1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0,
                ],
            },
        },
        Command::Uniform {
            location: 0,
            values: UniformValues::Matrix {
                columns: 4,
                rows: 4,
                values: vec![0.5; 16],
            },
        },
        Command::BindBuffer {
            target: BufferTarget::Array,
            buffer: Some(1),
        },
        Command::BufferData {
            target: BufferTarget::Array,
            source: BufferSource::Data(Data::Inline(&PIXELS)),
            usage: BufferUsage::DynamicDraw,
        },
        Command::BufferData {
            target: BufferTarget::ElementArray,
            source: BufferSource::Zeroed(1024),
            usage: BufferUsage::StaticDraw,
        },
        Command::EnableVertexAttribArray { index: 15 },
        Command::DisableVertexAttribArray { index: 0 },
        Command::VertexAttribPointer {
            index: 2,
            size: 4,
            kind: AttribType::Int2101010Rev,
            normalized: true,
            stride: 255,
            offset: 36,
        },
        Command::DrawArrays {
            mode: DrawMode::Lines,
            first: 0,
            count: 2,
        },
        Command::DrawElements {
            mode: DrawMode::Triangles,
            count: 36,
            kind: IndexType::UnsignedInt,
            offset: 12,
        },
        Command::Enable {
            capability: Capability::DepthTest,
        },
        Command::Disable {
            capability: Capability::Blend,
        },
        Command::BlendFunc {
            source: BlendFactor::SrcAlpha,
            destination: BlendFactor::OneMinusSrcAlpha,
        },
        Command::DepthMask { write: false },
        Command::Viewport {
            x: -5,
            y: 3,
            width: 1280,
            height: 720,
        },
        Command::Clear { mask: 0x4100 },
        Command::ActiveTexture { unit: 63 },
        Command::BindTexture {
            target: TextureTarget::Texture2dArray,
            texture: Some(2),
        },
        Command::TexParameter {
            target: TextureTarget::Texture2d,
            parameter: TextureParameter::CompareMode,
            value: 0x884E,
        },
        Command::TexParameterFloat {
            target: TextureTarget::Texture2dArray,
            parameter: TextureParameter::MinLod,
            value: -0.25,
        },
        Command::TexStorage2d {
            target: TextureTarget::Texture2d,
            levels: 1,
            format: SizedFormat::DepthComponent24,
            width: 2048,
            height: 2048,
        },
        Command::TexStorage3d {
            target: TextureTarget::Texture2dArray,
            levels: 5,
            format: SizedFormat::Rgba8,
            size: [16, 16, 23],
        },
        Command::TexSubImage3d {
            target: TextureTarget::Texture2dArray,
            level: 0,
            offset: [0, 0, 3],
            size: [16, 16, 1],
            format: PixelFormat::Rgba,
            kind: PixelType::UnsignedByte,
            store,
            pixels: Data::Inline(&PIXELS),
        },
        Command::GenerateMipmap {
            target: TextureTarget::Texture2dArray,
        },
        Command::BindFramebuffer {
            target: FramebufferTarget::Framebuffer,
            framebuffer: Some(3),
        },
        Command::FramebufferTexture2d {
            target: FramebufferTarget::Framebuffer,
            attachment: Attachment::Depth,
            texture_target: TextureImageTarget::Texture2d,
            texture: Some(2),
            level: 0,
        },
        Command::DrawBuffers {
            buffers: vec![ColorBuffer::None],
        },
        Command::ReadBuffer {
            source: ColorBuffer::None,
        },
        Command::BindFramebuffer {
            target: FramebufferTarget::DrawFramebuffer,
            framebuffer: None,
        },
        Command::ClearColor {
            color: [2.0, -1.0, 0.5, f32::INFINITY],
        },
        Command::ClearDepth { depth: 0.25 },
        Command::ClearStencil { value: -3 },
        Command::ColorMask {
            mask: [true, false, true, false],
        },
        Command::DepthFunc {
            func: CompareFunc::Gequal,
        },
        Command::DepthRange {
            near: 0.25,
            far: 1.0,
        },
        Command::CullFace {
            face: Face::FrontAndBack,
        },
        Command::FrontFace {
            mode: FrontFace::Cw,
        },
        Command::BlendEquation {
            rgb: BlendEquation::Min,
            alpha: BlendEquation::FuncReverseSubtract,
        },
        Command::BlendFuncSeparate {
            source_rgb: BlendFactor::SrcAlpha,
            destination_rgb: BlendFactor::OneMinusSrcAlpha,
            source_alpha: BlendFactor::ConstantColor,
            destination_alpha: BlendFactor::Zero,
        },
        Command::BlendColor {
            color: [0.0, 0.5, 1.0, 2.0],
        },
        Command::StencilFunc {
            face: Face::Back,
            func: CompareFunc::Greater,
            reference: -5,
            mask: 0xF0,
        },
        Command::StencilOp {
            face: Face::Front,
            fail: StencilAction::Zero,
            depth_fail: StencilAction::IncrWrap,
            pass: StencilAction::Invert,
        },
        Command::StencilMask {
            face: Face::Back,
            mask: u32::MAX,
        },
        Command::Scissor {
            x: -1,
            y: 2,
            width: 3,
            height: 100_000,
        },
        Command::LineWidth {
            width: f32::INFINITY,
        },
        Command::PolygonOffset {
            factor: 1.5,
            units: -2.0,
        },
        Command::SampleCoverage {
            value: 0.5,
            invert: true,
        },
        Command::Hint {
            target: HintTarget::FragmentShaderDerivative,
            mode: HintMode::Nicest,
        },
        Command::ClearBuffer {
            drawbuffer: 5,
            value: ClearValue::Color(Vec4Value::Uint([1, 2, 3, u32::MAX])),
        },
        Command::ClearBuffer {
            drawbuffer: 0,
            value: ClearValue::Color(Vec4Value::Int([-1, 2, -3, 4])),
        },
        Command::ClearBuffer {
            drawbuffer: 0,
            value: ClearValue::Color(Vec4Value::Float([0.5; 4])),
        },
        Command::ClearBuffer {
            drawbuffer: 0,
            value: ClearValue::Depth(0.5),
        },
        Command::ClearBuffer {
            drawbuffer: 0,
            value: ClearValue::Stencil(7),
        },
        Command::ClearBuffer {
            drawbuffer: 0,
            value: ClearValue::DepthStencil {
                depth: 1.0,
                stencil: 255,
            },
        },
        Command::BufferSubData {
            target: BufferTarget::CopyWrite,
            offset: 16,
            data: Data::Inline(&PIXELS),
        },
        Command::BufferSubData {
            target: BufferTarget::Array,
            offset: 0,
            data: Data::Transfer {
                offset: 16,
                len: 4000,
            },
        },
        Command::CopyBufferSubData {
            read: BufferTarget::CopyRead,
            write: BufferTarget::ElementArray,
            read_offset: 1,
            write_offset: 2,
            size: 3,
        },
        Command::VertexAttrib {
            index: 15,
            value: Vec4Value::Float([1.0, 2.0, 3.0, 4.0]),
        },
        Command::VertexAttribIPointer {
            index: 3,
            size: 2,
            kind: AttribType::UnsignedShort,
            stride: 255,
            offset: 8,
        },
        Command::VertexAttribDivisor {
            index: 3,
            divisor: u32::MAX,
        },
        Command::DrawArraysInstanced {
            mode: DrawMode::Points,
            first: 1,
            count: 2,
            instances: 3,
        },
        Command::DrawElementsInstanced {
            mode: DrawMode::TriangleFan,
            count: 6,
            kind: IndexType::UnsignedInt,
            offset: 8,
            instances: 9,
        },
        Command::CreateVertexArray { vertex_array: 6 },
        Command::BindVertexArray {
            vertex_array: Some(6),
        },
        Command::BindVertexArray { vertex_array: None },
        Command::DeleteVertexArray { vertex_array: 6 },
        Command::TexImage {
            target: ImageTarget::CubeMapNegativeZ,
            level: 3,
            internal: InternalFormat::Unsized(UnsizedFormat::LuminanceAlpha),
            size: [4, 4, 1],
            format: PixelFormat::LuminanceAlpha,
            kind: PixelType::UnsignedByte,
            store: PixelStore {
                alignment: 2,
                row_length: 5,
                skip_pixels: 1,
                skip_rows: 2,
                ..PixelStore::TIGHT
            },
            pixels: Some(Data::Inline(&PIXELS)),
        },
        Command::TexImage {
            target: ImageTarget::Texture3d,
            level: 0,
            internal: InternalFormat::Sized(SizedFormat::Rgba32f),
            size: [2048, 1, 2048],
            format: PixelFormat::Rgba,
            kind: PixelType::Float,
            store: PixelStore {
                image_height: 3,
                skip_images: 1,
                ..PixelStore::TIGHT
            },
            pixels: None,
        },
        Command::TexImage {
            target: ImageTarget::Texture2dArray,
            level: 14,
            internal: InternalFormat::Sized(SizedFormat::Rgba8ui),
            size: [0, 0, 0],
            format: PixelFormat::RgbaInteger,
            kind: PixelType::UnsignedByte,
            store: PixelStore::TIGHT,
            pixels: Some(Data::Transfer {
                offset: 16,
                len: 100,
            }),
        },
        Command::TexSubImage2d {
            target: ImageTarget::Texture2d,
            level: 14,
            offset: [16383, 0],
            size: [1, 16384],
            format: PixelFormat::Rgba,
            kind: PixelType::UnsignedByte,
            store: PixelStore::TIGHT,
            pixels: Data::Inline(&PIXELS),
        },
        Command::CopyTexSubImage {
            target: ImageTarget::Texture2dArray,
            level: 2,
            offset: [1, 2, 2047],
            x: 5,
            y: (1 << 31) - 1,
            width: 16384,
            height: 3,
        },
        Command::CreateSampler { sampler: 7 },
        Command::BindSampler {
            unit: 63,
            sampler: Some(7),
        },
        Command::SamplerParameter {
            sampler: 7,
            parameter: TextureParameter::CompareFunc,
            value: 0x0207,
        },
        Command::SamplerParameterFloat {
            sampler: 7,
            parameter: TextureParameter::MaxLod,
            value: -2.5,
        },
        Command::BindSampler {
            unit: 0,
            sampler: None,
        },
        Command::DeleteSampler { sampler: 7 },
        Command::CreateRenderbuffer { renderbuffer: 9 },
        Command::RenderbufferStorage {
            renderbuffer: 9,
            samples: 16,
            format: RenderbufferFormat::Depth32fStencil8,
            width: 16384,
            height: 1,
        },
        Command::RenderbufferStorage {
            renderbuffer: 9,
            samples: 0,
            format: RenderbufferFormat::Rgba32ui,
            width: 0,
            height: 0,
        },
        Command::FramebufferRenderbuffer {
            target: FramebufferTarget::ReadFramebuffer,
            attachment: Attachment::DepthStencil,
            renderbuffer: Some(9),
        },
        Command::FramebufferRenderbuffer {
            target: FramebufferTarget::Framebuffer,
            attachment: Attachment::Color5,
            renderbuffer: None,
        },
        Command::FramebufferTextureLayer {
            target: FramebufferTarget::DrawFramebuffer,
            attachment: Attachment::Color0,
            texture: Some(2),
            level: 14,
            layer: 2047,
        },
        Command::FramebufferTextureLayer {
            target: FramebufferTarget::Framebuffer,
            attachment: Attachment::Stencil,
            texture: None,
            level: 0,
            layer: 0,
        },
        Command::BlitFramebuffer {
            source: [i32::MIN, 0, -1, i32::MAX],
            destination: [0, 0, 4, 4],
            mask: 0x4500,
            linear: false,
        },
        Command::BlitFramebuffer {
            source: [4, 4, 0, 0],
            destination: [i32::MAX, 0, 0, 1],
            mask: 0x4000,
            linear: true,
        },
        Command::DeleteRenderbuffer { renderbuffer: 9 },
        Command::CreateQuery { query: 11 },
        Command::BeginQuery {
            target: QueryTarget::AnySamplesPassedConservative,
            query: 11,
        },
        Command::EndQuery {
            target: QueryTarget::AnySamplesPassedConservative,
            serial: u32::MAX,
        },
        Command::BeginQuery {
            target: QueryTarget::TransformFeedbackPrimitivesWritten,
            query: 11,
        },
        Command::EndQuery {
            target: QueryTarget::TransformFeedbackPrimitivesWritten,
            serial: 0,
        },
        Command::DeleteQuery { query: 11 },
        Command::BindBuffer {
            target: BufferTarget::Uniform,
            buffer: Some(1),
        },
        Command::BindUniformBuffer {
            index: 0,
            buffer: Some(1),
            range: None,
        },
        Command::BindUniformBuffer {
            index: 255,
            buffer: Some(1),
            range: Some((u64::MAX - 1, 1)),
        },
        Command::BindUniformBuffer {
            index: 3,
            buffer: None,
            range: None,
        },
        Command::UniformBlockBinding {
            program: 5,
            block: "_bLights[1]",
            binding: 255,
        },
        Command::PrimitiveRestart { on: false },
        Command::PrimitiveRestart { on: true },
        Command::DeleteShader { shader: 4 },
        Command::DeleteBuffer { buffer: 1 },
        Command::DeleteTexture { texture: 2 },
        Command::DeleteFramebuffer { framebuffer: 3 },
        Command::DeleteProgram { program: 5 },
    ]
}

/// The ids that exist before `all_commands` runs.
fn initial_ids() -> Table {
    Table::with(&[
        (IdKind::Context, 1),
        (IdKind::Uniform, 0),
        (IdKind::Uniform, 1),
    ])
}

#[test]
fn every_command_round_trips() {
    let commands = all_commands();
    let mut encoder = Encoder::new(1 << 20);
    for command in &commands {
        encoder.push(command).expect("fits");
    }
    let mut ids = initial_ids();
    let mut decoder = Decoder::new(encoder.bytes(), 4096);
    let mut decoded = Vec::new();
    while let Some(result) = decoder.next(&ids) {
        let command = result.unwrap_or_else(|e| panic!("record {}: {e:?}", decoded.len()));
        ids.apply(&command);
        decoded.push(command);
    }
    assert_eq!(decoded, commands);
}

#[test]
fn the_encoder_refuses_bad_uniform_shapes() {
    let float = |components: u8, count: usize| UniformValues::Float {
        components,
        values: vec![0.0; count],
    };
    let matrix = |columns: u8, rows: u8, count: usize| UniformValues::Matrix {
        columns,
        rows,
        values: vec![0.0; count],
    };
    let bad = [
        float(0, 1),
        float(5, 5),
        float(2, 3),
        float(2, 0),
        matrix(1, 2, 2),
        matrix(2, 5, 10),
        matrix(16, 2, 32),
        matrix(255, 255, 255),
        matrix(2, 2, 5),
        matrix(2, 3, 0),
    ];
    for values in bad {
        let mut encoder = Encoder::new(1 << 16);
        let command = Command::Uniform {
            location: 0,
            values,
        };
        assert!(encoder.push(&command).is_err(), "{command:?}");
    }
}

#[test]
fn a_full_buffer_keeps_its_records() {
    let mut encoder = Encoder::new(30);
    encoder
        .push(&Command::UseContext { context: 1 })
        .expect("12 bytes");
    encoder
        .push(&Command::CreateBuffer { buffer: 1 })
        .expect("24 bytes");
    assert!(matches!(
        encoder.push(&Command::CreateBuffer { buffer: 2 }),
        Err(Error::Full)
    ));
    assert_eq!(encoder.bytes().len(), 24);
    encoder.clear();
    assert!(encoder.is_empty());
    let big = vec![0u8; 64 << 10 | 1];
    let mut encoder = Encoder::new(1 << 20);
    assert!(matches!(
        encoder.push(&Command::CompileShader {
            shader: 1,
            source: Data::Inline(&big)
        }),
        Err(Error::TooLong { .. })
    ));
    assert!(
        encoder
            .push(&Command::DrawBuffers {
                buffers: vec![ColorBuffer::None; 7]
            })
            .is_err()
    );
}

/// A record of `op` with `payload`, its header's length being `announced`.
fn record(op: u32, announced: u32, payload: &[u8]) -> Vec<u8> {
    let mut bytes = op.to_le_bytes().to_vec();
    bytes.extend_from_slice(&announced.to_le_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

/// The payload of `words`, each a little-endian `u32`.
fn words(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// A well-formed record of `words`.
fn rec(op: u32, payload: &[u32]) -> Vec<u8> {
    let payload = words(payload);
    record(op, payload.len() as u32, &payload)
}

fn rec_bytes(op: u32, payload: &[u8]) -> Vec<u8> {
    record(op, payload.len() as u32, payload)
}

/// The error of the first record of `bytes`, with the ids of
/// `initial_ids` plus buffer 1, shader 4, program 5, and a transfer area of
/// 4096 bytes.
fn first_error(bytes: &[u8]) -> Option<Error> {
    let ids = Table::with(&[
        (IdKind::Context, 1),
        (IdKind::Buffer, 1),
        (IdKind::Shader, 4),
        (IdKind::Program, 5),
        (IdKind::Uniform, 0),
        (IdKind::Sampler, 2),
        (IdKind::Renderbuffer, 3),
        (IdKind::Texture, 6),
        (IdKind::Query, 8),
    ]);
    let mut decoder = Decoder::new(bytes, 4096);
    let result = decoder.next(&ids)?;
    let error = result.err()?;
    assert!(decoder.next(&ids).is_none(), "nothing after an error");
    Some(error)
}

#[test]
#[allow(clippy::too_many_lines, reason = "one line per hostile case")]
fn hostile_records_give_their_errors() {
    use Error as E;
    let inline_too_large = {
        let mut payload = words(&[4]);
        payload.push(0);
        payload.extend_from_slice(&(64u32 << 10 | 1).to_le_bytes());
        payload.extend(vec![0u8; 64 << 10 | 1]);
        rec_bytes(12, &payload)
    };
    let transfer = |offset: u64, len: u64| {
        let mut payload = words(&[4]);
        payload.push(1);
        payload.extend_from_slice(&offset.to_le_bytes());
        payload.extend_from_slice(&len.to_le_bytes());
        rec_bytes(12, &payload)
    };
    let uniform = |kind: u8, components: u8, count: u32, values: usize| {
        let mut payload = words(&[0]);
        payload.extend([kind, components]);
        payload.extend_from_slice(&count.to_le_bytes());
        payload.extend(vec![0u8; values * 4]);
        rec_bytes(16, &payload)
    };
    let pointer = |index: u32, size: u8, kind: u32, normalized: u8, stride: u32| {
        let mut payload = words(&[index]);
        payload.push(size);
        payload.extend(words(&[kind]));
        payload.push(normalized);
        payload.extend(words(&[stride, 0]));
        rec_bytes(21, &payload)
    };
    let cases: Vec<(&str, Vec<u8>, Matcher)> = vec![
        ("a header cut short", vec![1, 0, 0, 0, 4], |e| {
            matches!(e, E::Truncated { .. })
        }),
        ("a length past the end", record(1, 100, &words(&[1])), |e| {
            matches!(
                e,
                E::Truncated {
                    needed: 100,
                    available: 4
                }
            )
        }),
        (
            "a length of u32::MAX",
            record(1, u32::MAX, &words(&[1])),
            |e| matches!(e, E::Truncated { .. }),
        ),
        ("bytes after the fields", rec(1, &[1, 0]), |e| {
            matches!(e, E::TrailingBytes(4))
        }),
        (
            "fields past the record",
            record(17, 4, &words(&[0x8892, 1])),
            |e| matches!(e, E::Truncated { .. }),
        ),
        ("an unknown command", rec(999, &[]), |e| {
            matches!(e, E::UnknownCommand(999))
        }),
        ("command 0", rec(0, &[]), |e| {
            matches!(e, E::UnknownCommand(0))
        }),
        ("an unknown context", rec(1, &[2]), |e| {
            matches!(
                e,
                E::UnknownId {
                    kind: IdKind::Context,
                    id: 2
                }
            )
        }),
        ("an unknown buffer", rec(17, &[0x8892, 9]), |e| {
            matches!(
                e,
                E::UnknownId {
                    kind: IdKind::Buffer,
                    id: 9
                }
            )
        }),
        ("an unknown program", rec(15, &[6]), |e| {
            matches!(
                e,
                E::UnknownId {
                    kind: IdKind::Program,
                    ..
                }
            )
        }),
        (
            "an unknown uniform",
            rec_bytes(16, &[words(&[3]), vec![0, 1], words(&[1, 0])].concat()),
            |e| {
                matches!(
                    e,
                    E::UnknownId {
                        kind: IdKind::Uniform,
                        id: 3
                    }
                )
            },
        ),
        ("a new id 0", rec(2, &[0]), |e| {
            matches!(
                e,
                E::IdInUse {
                    kind: IdKind::Buffer,
                    id: 0
                }
            )
        }),
        ("a new id in use", rec(2, &[1]), |e| {
            matches!(e, E::IdInUse { id: 1, .. })
        }),
        // 0x88EA is a usage (`DYNAMIC_COPY`), next to the pixel buffer
        // targets.
        ("a buffer target that is none", rec(17, &[0x88EA, 1]), |e| {
            matches!(e, E::BadEnum { value: 0x88EA, .. })
        }),
        (
            "a buffer usage",
            rec_bytes(
                18,
                &[words(&[0x8892, 0x1234]), vec![1], words(&[4])].concat(),
            ),
            |e| matches!(e, E::BadEnum { value: 0x1234, .. }),
        ),
        (
            "a buffer source tag",
            rec_bytes(18, &[words(&[0x8892, 0x88E4]), vec![2]].concat()),
            |e| {
                matches!(
                    e,
                    E::BadEnum {
                        what: "buffer source",
                        ..
                    }
                )
            },
        ),
        (
            "inline data past the record",
            rec_bytes(
                12,
                &[words(&[4]), vec![0], words(&[10]), vec![1, 2]].concat(),
            ),
            |e| matches!(e, E::Truncated { .. }),
        ),
        ("inline data over 64 KiB", inline_too_large, |e| {
            matches!(e, E::TooLong { .. })
        }),
        ("a transfer range past the area", transfer(4000, 97), |e| {
            matches!(
                e,
                E::OutsideArea {
                    offset: 4000,
                    len: 97,
                    area: 4096
                }
            )
        }),
        ("a transfer range that wraps", transfer(u64::MAX, 2), |e| {
            matches!(e, E::OutsideArea { .. })
        }),
        (
            "a data tag",
            rec_bytes(12, &[words(&[4]), vec![9]].concat()),
            |e| {
                matches!(
                    e,
                    E::BadEnum {
                        what: "data tag",
                        ..
                    }
                )
            },
        ),
        ("a capability", rec(24, &[0x0B72]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        ("a blend factor", rec(26, &[0x0302, 0x0309]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        ("a draw mode", rec(22, &[7, 0, 3]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        ("a negative count", rec(22, &[4, 0, 0x8000_0000]), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        ("an index type", rec(23, &[4, 3, 0x1406, 0]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        ("a clear bit", rec(29, &[0x4001]), |e| {
            matches!(
                e,
                E::BadEnum {
                    what: "clear mask",
                    ..
                }
            )
        }),
        ("a shader type", rec(8, &[6, 0x8DD9]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        ("a boolean of 2", rec_bytes(27, &[2]), |e| {
            matches!(
                e,
                E::OutOfRange {
                    what: "boolean",
                    ..
                }
            )
        }),
        ("attribute 16", rec(19, &[16]), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        ("attribute size 5", pointer(0, 5, 0x1406, 0, 0), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        (
            "a packed attribute of size 3",
            pointer(0, 3, 0x8D9F, 0, 0),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        ("a FIXED attribute", pointer(0, 2, 0x140C, 0, 0), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        ("a stride of 256", pointer(0, 2, 0x1406, 0, 256), |e| {
            matches!(e, E::OutOfRange { what: "stride", .. })
        }),
        ("texture unit 64", rec(30, &[64]), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        (
            "a texture parameter value",
            rec(32, &[0x0DE1, 0x2800, 0x2700]),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "a compressed format",
            rec(33, &[0x0DE1, 1, 0x9274, 4, 4]),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "a 3D target for texStorage2D",
            rec(33, &[0x806F, 1, 0x8058, 4, 4]),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "a texture of width 0",
            rec(33, &[0x0DE1, 1, 0x8058, 0, 4]),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a texture over 16384",
            rec(33, &[0x0DE1, 1, 0x8058, 16385, 4]),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        ("16 levels", rec(34, &[0x8C1A, 16, 0x8058, 4, 4, 4]), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        (
            "an upload with alignment 3",
            rec_bytes(
                35,
                &[
                    words(&[
                        0x8C1A, 0, 0, 0, 0, 1, 1, 1, 0x1908, 0x1401, 3, 0, 0, 0, 0, 0,
                    ]),
                    vec![0],
                    words(&[4]),
                    vec![0; 4],
                ]
                .concat(),
            ),
            |e| {
                matches!(
                    e,
                    E::OutOfRange {
                        what: "pixel alignment",
                        ..
                    }
                )
            },
        ),
        (
            "an upload with a pixel type",
            rec_bytes(
                35,
                &[
                    words(&[
                        0x8C1A, 0, 0, 0, 0, 1, 1, 1, 0x1908, 0x140C, 1, 0, 0, 0, 0, 0,
                    ]),
                    vec![0],
                    words(&[4]),
                    vec![0; 4],
                ]
                .concat(),
            ),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "an attachment of color 6",
            rec(38, &[0x8D40, 0x8CE6, 0x0DE1, 0, 0]),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        ("7 draw buffers", rec(39, &[7, 0, 0, 0, 0, 0, 0, 0]), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        ("a draw buffer", rec(39, &[1, 0x0404]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        ("uniform components 0", uniform(0, 0, 1, 1), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        ("uniform values not a multiple", uniform(0, 3, 4, 4), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        (
            "2^30 uniform values in 8 bytes",
            uniform(0, 1, 1 << 30, 2),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "16384 uniform values in 8 bytes",
            uniform(0, 1, 16384, 2),
            |e| matches!(e, E::Truncated { .. }),
        ),
        ("a uniform type", uniform(4, 1, 1, 1), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        ("a matrix of 5 columns", uniform(3, 0x52, 10, 10), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        ("a matrix of 1 row", uniform(3, 0x21, 2, 2), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        ("a matrix cut short", uniform(3, 0x33, 6, 6), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        ("a vector of 5 unsigned", uniform(2, 5, 5, 5), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        (
            "a float parameter that is not a level of detail",
            rec(42, &[0x0DE1, 0x2800, 1.0f32.to_bits()]),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "a level of detail that is not finite",
            rec(42, &[0x0DE1, 0x813A, f32::NAN.to_bits()]),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        ("a detach of an unknown shader", rec(41, &[0, 9]), |e| {
            matches!(e, E::UnknownId { .. })
        }),
        // The records of step 5b1.
        ("a clear depth over 1", rec(44, &[2.0f32.to_bits()]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        (
            "a clear depth of NaN",
            rec(44, &[f32::NAN.to_bits()]),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        ("a color mask of 2", rec_bytes(46, &[1, 2, 0, 1]), |e| {
            matches!(e, E::BadEnum { .. } | E::OutOfRange { .. })
        }),
        ("a depth function", rec(47, &[0x0208]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        (
            "a depth range below 0",
            rec(48, &[(-0.5f32).to_bits(), 1.0f32.to_bits()]),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        ("a cull face of LEFT", rec(49, &[0x0406]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        ("a front face", rec(50, &[0x0902]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        ("a blend equation", rec(51, &[0x8006, 0x8009]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        ("a blend factor", rec(52, &[1, 1, 1, 0x0309]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        ("a blend color cut short", rec(53, &[0, 0, 0]), |e| {
            matches!(e, E::Truncated { .. })
        }),
        ("a stencil face", rec(54, &[0x0406, 0x0207, 0, 0]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        (
            "a stencil action",
            rec(55, &[0x0408, 0x1E00, 0x1E04, 0x1E00]),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        ("a stencil mask face", rec(56, &[0, 1]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        (
            "a scissor wider than 2^31-1",
            rec(57, &[0, 0, 1 << 31, 1]),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        ("a line width of 0", rec(58, &[0]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        ("a line width of NaN", rec(58, &[f32::NAN.to_bits()]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        (
            "a sample coverage over 1",
            rec_bytes(60, &[words(&[1.5f32.to_bits()]), vec![0]].concat()),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        ("a hint target", rec(61, &[0x0C50, 0x1102]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        ("a hint mode", rec(61, &[0x8192, 0x1103]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        (
            "a color clear of draw buffer 6",
            rec_bytes(62, &[words(&[6]), vec![0, 0], words(&[0; 4])].concat()),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a depth clear of draw buffer 1",
            rec_bytes(62, &[words(&[1]), vec![1], words(&[0])].concat()),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a clear buffer kind",
            rec_bytes(62, &[words(&[0]), vec![4], words(&[0])].concat()),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "a clear value type",
            rec_bytes(62, &[words(&[0]), vec![0, 3], words(&[0; 4])].concat()),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "sub-data at a target outside WebGL 2 (DRAW_INDIRECT_BUFFER)",
            rec_bytes(
                63,
                &[
                    words(&[0x8F3F]),
                    0u64.to_le_bytes().to_vec(),
                    vec![0],
                    words(&[0]),
                ]
                .concat(),
            ),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "sub-data at an offset over 2^31-1",
            rec_bytes(
                63,
                &[
                    words(&[0x8892]),
                    (1u64 << 31).to_le_bytes().to_vec(),
                    vec![0],
                    words(&[0]),
                ]
                .concat(),
            ),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "sub-data past the transfer area",
            rec_bytes(
                63,
                &[
                    words(&[0x8892]),
                    0u64.to_le_bytes().to_vec(),
                    vec![1],
                    4000u64.to_le_bytes().to_vec(),
                    200u64.to_le_bytes().to_vec(),
                ]
                .concat(),
            ),
            |e| matches!(e, E::OutsideArea { .. }),
        ),
        (
            "a copy of a target that is none",
            rec_bytes(64, &[words(&[0x88EA, 0x8F37]), vec![0; 24]].concat()),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "a copy of 2^32 bytes",
            rec_bytes(
                64,
                &[
                    words(&[0x8F36, 0x8F37]),
                    vec![0; 16],
                    (1u64 << 32).to_le_bytes().to_vec(),
                ]
                .concat(),
            ),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a current value of attribute 16",
            rec_bytes(65, &[words(&[16]), vec![0], words(&[0; 4])].concat()),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a current value cut short",
            rec_bytes(65, &[words(&[0]), vec![2], words(&[0; 3])].concat()),
            |e| matches!(e, E::Truncated { .. }),
        ),
        (
            "an integer pointer of floats",
            rec_bytes(66, &[words(&[0]), vec![4], words(&[0x1406, 0, 0])].concat()),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "an integer pointer of size 5",
            rec_bytes(66, &[words(&[0]), vec![5], words(&[0x1404, 0, 0])].concat()),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "an integer pointer of stride 256",
            rec_bytes(
                66,
                &[words(&[0]), vec![4], words(&[0x1404, 256, 0])].concat(),
            ),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        ("a divisor of attribute 16", rec(67, &[16, 1]), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        ("2^31 instances", rec(68, &[4, 0, 3, 1 << 31]), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        (
            "an instanced index type",
            rec(69, &[4, 3, 0x1402, 0, 1]),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        ("a vertex array id 0", rec(70, &[0]), |e| {
            matches!(e, E::IdInUse { .. })
        }),
        ("an unknown vertex array", rec(71, &[3]), |e| {
            matches!(
                e,
                E::UnknownId {
                    kind: IdKind::VertexArray,
                    id: 3
                }
            )
        }),
        ("a bind of an unknown vertex array", rec(72, &[3]), |e| {
            matches!(e, E::UnknownId { .. })
        }),
    ];
    let cases = cases
        .into_iter()
        .chain(hostile_texture_records())
        .chain(hostile_framebuffer_records())
        .chain(hostile_uniform_buffer_records());
    for (name, bytes, expected) in cases {
        let error = first_error(&bytes).unwrap_or_else(|| panic!("{name}: no error"));
        assert!(expected(&error), "{name}: {error:?}");
    }
}

/// A `TexImage` record (op 73): `numbers` are the target, level, internal
/// format, width, height, depth, format, type and the six unpack
/// parameters; then the source tag and the data.
fn tex_image(numbers: [u32; 15], tail: &[u8]) -> Vec<u8> {
    let mut payload = words(&numbers);
    payload.extend_from_slice(tail);
    rec_bytes(73, &payload)
}

/// The hostile records of step 5b2 (textures and samplers).
#[allow(clippy::too_many_lines, reason = "one line per hostile case")]
fn hostile_texture_records() -> Vec<(&'static str, Vec<u8>, Matcher)> {
    use Error as E;
    const T2D: u32 = 0x0DE1;
    const T3D: u32 = 0x806F;
    const RGBA8: u32 = 0x8058;
    const RGBA: u32 = 0x1908;
    const UB: u32 = 0x1401;
    let image = |target, size: [u32; 3], store: [u32; 6]| {
        let mut numbers = [target, 0, RGBA8, 0, 0, 0, RGBA, UB, 0, 0, 0, 0, 0, 0];
        numbers[3..6].copy_from_slice(&size);
        numbers[8..].copy_from_slice(&store);
        numbers
    };
    let full = |n: [u32; 14], extra: u32| {
        let mut all = [0u32; 15];
        all[..14].copy_from_slice(&n);
        all[14] = extra;
        all
    };
    let tight = [1, 0, 0, 0, 0, 0];
    let null = |n: [u32; 14]| {
        let mut payload = words(&n);
        payload.push(0);
        rec_bytes(73, &payload)
    };
    let mut transfer = words(&image(T2D, [4, 4, 1], tight));
    transfer.push(1);
    transfer.push(1);
    transfer.extend_from_slice(&4000u64.to_le_bytes());
    transfer.extend_from_slice(&200u64.to_le_bytes());
    vec![
        (
            "a 2D image of depth 2",
            null(image(T2D, [1, 1, 2], tight)),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a 2D image wider than 16384",
            null(image(T2D, [16385, 1, 1], tight)),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a 3D image deeper than 2048",
            null(image(T3D, [1, 1, 2049], tight)),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "an image height in a 2D upload",
            null(image(T2D, [1, 1, 1], [1, 0, 1, 0, 0, 0])),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "image skips in a 2D upload",
            null(image(T2D, [1, 1, 1], [1, 0, 0, 0, 0, 1])),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a skip of 2^31 rows",
            null(image(T3D, [1, 1, 1], [1, 0, 0, 0, 1 << 31, 0])),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "an alignment of 3",
            null(image(T2D, [1, 1, 1], [3, 0, 0, 0, 0, 0])),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a compressed internal format",
            tex_image(
                full(
                    {
                        let mut n = image(T2D, [4, 4, 1], tight);
                        n[2] = 0x83F0;
                        n
                    },
                    0,
                ),
                &[],
            ),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "a level of 15",
            null({
                let mut n = image(T2D, [1, 1, 1], tight);
                n[1] = 15;
                n
            }),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "an image source tag of 2",
            {
                let mut payload = words(&image(T2D, [1, 1, 1], tight));
                payload.push(2);
                rec_bytes(73, &payload)
            },
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "image data past the transfer area",
            rec_bytes(73, &transfer),
            |e| matches!(e, E::OutsideArea { .. }),
        ),
        (
            "a sub upload of a 3D target",
            rec(74, &[T3D, 0, 0, 0, 1, 1, RGBA, UB, 1, 0, 0, 0, 0, 0]),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "a sub upload of the cube map target",
            rec(74, &[0x8513, 0, 0, 0, 1, 1, RGBA, UB, 1, 0, 0, 0, 0, 0]),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "a copy from x 2^31",
            rec(75, &[T2D, 0, 0, 0, 0, 1 << 31, 0, 1, 1]),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a copy into layer 1 of a 2D texture",
            rec(75, &[T2D, 0, 0, 0, 1, 0, 0, 1, 1]),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a copy wider than 16384",
            rec(75, &[T2D, 0, 0, 0, 0, 0, 0, 16385, 1]),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        ("a sampler id 0", rec(76, &[0]), |e| {
            matches!(e, E::IdInUse { .. })
        }),
        ("a sampler id in use", rec(76, &[2]), |e| {
            matches!(e, E::IdInUse { .. })
        }),
        ("a delete of an unknown sampler", rec(77, &[3]), |e| {
            matches!(
                e,
                E::UnknownId {
                    kind: IdKind::Sampler,
                    id: 3
                }
            )
        }),
        ("a sampler on unit 64", rec(78, &[64, 2]), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        ("an unknown sampler on a unit", rec(78, &[0, 9]), |e| {
            matches!(e, E::UnknownId { .. })
        }),
        ("a base level of a sampler", rec(79, &[2, 0x813C, 0]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        (
            "a sampler filter of desktop GL",
            rec(79, &[2, 0x2800, 0x2900]),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "a NaN level of detail",
            rec(80, &[2, 0x813A, f32::NAN.to_bits()]),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "a float filter of a sampler",
            rec(80, &[2, 0x2801, 1.0f32.to_bits()]),
            |e| matches!(e, E::BadEnum { .. }),
        ),
    ]
}

/// The hostile records of step 5b3 (renderbuffers, layers, blits,
/// queries); renderbuffer 3, texture 6 and query 8 exist.
#[allow(clippy::too_many_lines, reason = "one line per hostile case")]
fn hostile_framebuffer_records() -> Vec<(&'static str, Vec<u8>, Matcher)> {
    use Error as E;
    const RGBA8: u32 = 0x8058;
    const FB: u32 = 0x8D40;
    const C0: u32 = 0x8CE0;
    const AS: u32 = 0x8C2F;
    let blit = |rects: [i32; 8], mask: u32, linear: u8| {
        let mut payload: Vec<u8> = rects.iter().flat_map(|v| v.to_le_bytes()).collect();
        payload.extend_from_slice(&mask.to_le_bytes());
        payload.push(linear);
        rec_bytes(86, &payload)
    };
    vec![
        ("a renderbuffer that exists", rec(81, &[3]), |e| {
            matches!(e, E::IdInUse { .. })
        }),
        ("a renderbuffer id 0", rec(81, &[0]), |e| {
            matches!(e, E::IdInUse { .. })
        }),
        ("a delete of an unknown renderbuffer", rec(82, &[4]), |e| {
            matches!(e, E::UnknownId { .. })
        }),
        (
            "storage of an unknown renderbuffer",
            rec(83, &[4, 0, RGBA8, 1, 1]),
            |e| matches!(e, E::UnknownId { .. }),
        ),
        ("17 samples", rec(83, &[3, 17, RGBA8, 1, 1]), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        (
            "an unsized renderbuffer format",
            rec(83, &[3, 0, 0x1908, 1, 1]),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "a renderbuffer format that no extension makes renderable (RGB16F)",
            rec(83, &[3, 0, 0x881B, 1, 1]),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "a multisample integer renderbuffer",
            rec(83, &[3, 4, 0x8D7C, 1, 1]),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a renderbuffer over 16384",
            rec(83, &[3, 0, RGBA8, 16385, 1]),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a renderbuffer of height 2^32-1",
            rec(83, &[3, 0, RGBA8, 1, u32::MAX]),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        ("a truncated storage", rec(83, &[3, 0, RGBA8, 1]), |e| {
            matches!(e, E::Truncated { .. })
        }),
        (
            "an attachment of an unknown renderbuffer",
            rec(84, &[FB, C0, 4]),
            |e| matches!(e, E::UnknownId { .. }),
        ),
        (
            "a renderbuffer at COLOR_ATTACHMENT6",
            rec(84, &[FB, C0 + 6, 3]),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "a renderbuffer at framebuffer target RENDERBUFFER",
            rec(84, &[0x8D41, C0, 3]),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "a layer of an unknown texture",
            rec(85, &[FB, C0, 5, 0, 0]),
            |e| matches!(e, E::UnknownId { .. }),
        ),
        ("layer 2048", rec(85, &[FB, C0, 6, 0, 2048]), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        ("level 15 of a layer", rec(85, &[FB, C0, 6, 15, 0]), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        ("a blit mask bit", blit([0; 8], 0x8000, 0), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        ("a linear depth blit", blit([0; 8], 0x0100, 1), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        ("a linear tag 2", blit([0; 8], 0x4000, 2), |e| {
            matches!(
                e,
                E::OutOfRange {
                    what: "boolean",
                    ..
                }
            )
        }),
        (
            "a blit span over 2^31-1",
            blit([-1, 0, i32::MAX, 0, 0, 0, 0, 0], 0x4000, 0),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a destination span over 2^31-1",
            blit([0, 0, 0, 0, 0, i32::MIN, 0, i32::MAX], 0x4000, 0),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        ("a truncated blit", rec(86, &[0, 0, 0, 0]), |e| {
            matches!(e, E::Truncated { .. })
        }),
        ("a query that exists", rec(87, &[8]), |e| {
            matches!(e, E::IdInUse { .. })
        }),
        ("a delete of an unknown query", rec(88, &[9]), |e| {
            matches!(e, E::UnknownId { .. })
        }),
        ("a begin of an unknown query", rec(89, &[AS, 9]), |e| {
            matches!(e, E::UnknownId { .. })
        }),
        ("a query target", rec(89, &[0x8C87, 8]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        ("an end of a bad target", rec(90, &[0, 1]), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        ("bytes after an end", rec(90, &[AS, 1, 0]), |e| {
            matches!(e, E::TrailingBytes(4))
        }),
        ("an unknown op", rec(91, &[]), |e| {
            matches!(e, E::UnknownCommand(91))
        }),
    ]
}

/// The hostile records of the uniform buffers (ADR 0180); buffer 1 and
/// program 5 exist.
fn hostile_uniform_buffer_records() -> Vec<(&'static str, Vec<u8>, Matcher)> {
    use Error as E;
    let bind = |index: u32, buffer: u32, ranged: u8, offset: u64, size: u64| {
        let mut payload = words(&[index, buffer]);
        payload.push(ranged);
        payload.extend_from_slice(&offset.to_le_bytes());
        payload.extend_from_slice(&size.to_le_bytes());
        rec_bytes(120, &payload)
    };
    let binding = |program: u32, name: &[u8], point: u32| {
        let mut payload = words(&[program, name.len() as u32]);
        payload.extend_from_slice(name);
        payload.extend(words(&[point]));
        rec_bytes(121, &payload)
    };
    vec![
        ("a binding point past the cap", bind(256, 1, 0, 0, 0), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        ("an unknown uniform buffer", bind(0, 2, 0, 0, 0), |e| {
            matches!(e, E::UnknownId { .. })
        }),
        ("a range without a size", bind(0, 1, 1, 16, 0), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        ("a range that wraps", bind(0, 1, 1, u64::MAX, 1), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        ("a range without a buffer", bind(0, 0, 1, 0, 16), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        ("numbers without a range", bind(0, 1, 0, 0, 16), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        ("a range flag of 2", bind(0, 1, 2, 0, 16), |e| {
            matches!(e, E::BadEnum { .. } | E::OutOfRange { .. })
        }),
        (
            "a block of an unknown program",
            binding(6, b"_bB", 0),
            |e| matches!(e, E::UnknownId { .. }),
        ),
        ("a block without a name", binding(5, b"", 0), |e| {
            matches!(e, E::BadText(_))
        }),
        ("a block name with a NUL", binding(5, b"_b\0B", 0), |e| {
            matches!(e, E::BadText(_))
        }),
        (
            "a block name that is not UTF-8",
            binding(5, b"_b\xff", 0),
            |e| matches!(e, E::BadText(_)),
        ),
        (
            "a block name that is too long",
            binding(5, &[b'a'; 2049], 0),
            |e| matches!(e, E::TooLong { .. }),
        ),
        (
            "a block's binding point past the cap",
            binding(5, b"_bB", 256),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a target outside WebGL 2 (DRAW_INDIRECT_BUFFER) of a bind",
            rec(17, &[0x8F3F, 1]),
            |e| matches!(e, E::BadEnum { .. }),
        ),
    ]
}

#[test]
fn a_record_after_good_ones_stops_the_decoder() {
    let mut bytes = rec(1, &[1]);
    bytes.extend(rec(2, &[7]));
    bytes.extend(rec(999, &[]));
    bytes.extend(rec(2, &[8]));
    let mut ids = initial_ids();
    let mut decoder = Decoder::new(&bytes, 0);
    let mut results = Vec::new();
    while let Some(result) = decoder.next(&ids) {
        if let Ok(command) = &result {
            ids.apply(command);
        }
        results.push(result.is_ok());
    }
    assert_eq!(results, [true, true, false]);
    // Without a transfer area every transfer reference is outside.
    let reference = {
        let mut payload = words(&[4]);
        payload.push(1);
        payload.extend_from_slice(&0u64.to_le_bytes());
        payload.extend_from_slice(&1u64.to_le_bytes());
        rec_bytes(12, &payload)
    };
    let ids = Table::with(&[(IdKind::Shader, 4)]);
    assert!(matches!(
        Decoder::new(&reference, 0).next(&ids),
        Some(Err(Error::OutsideArea { area: 0, .. }))
    ));
}

#[test]
fn uniform_names_round_trip_and_hostile_lists_fail() {
    let names = vec![
        UniformName {
            name: "u_mode".to_owned(),
            size: 1,
        },
        UniformName {
            name: "s.lights[0]".to_owned(),
            size: 8,
        },
    ];
    assert_eq!(
        decode_uniform_names(&encode_uniform_names(&names)).ok(),
        Some(names)
    );
    let list = |entries: &[(&[u8], u32)], count: u32| {
        let mut bytes = count.to_le_bytes().to_vec();
        for (name, size) in entries {
            bytes.extend_from_slice(&(name.len() as u32).to_le_bytes());
            bytes.extend_from_slice(name);
            bytes.extend_from_slice(&size.to_le_bytes());
        }
        bytes
    };
    let hostile: [(&str, Vec<u8>); 8] = [
        ("count past the end", list(&[(b"a", 1)], 2)),
        ("count over the maximum", list(&[], 4097)),
        ("an empty name", list(&[(b"", 1)], 1)),
        ("a NUL", list(&[(b"a\0b", 1)], 1)),
        ("not UTF-8", list(&[(b"\xff", 1)], 1)),
        ("size 0", list(&[(b"a", 0)], 1)),
        ("too many elements", list(&[(b"a", 8000), (b"b", 193)], 2)),
        (
            "bytes after the list",
            [list(&[(b"a", 1)], 1), vec![0]].concat(),
        ),
    ];
    for (name, bytes) in hostile {
        assert!(decode_uniform_names(&bytes).is_err(), "{name}");
    }
    let long = vec![b'a'; 2049];
    assert!(decode_uniform_names(&list(&[(&long, 1)], 1)).is_err());
}

fn ready() -> Ready {
    Ready {
        vendor: "Mesa".to_owned(),
        renderer: "llvmpipe".to_owned(),
        version: "OpenGL ES 3.2".to_owned(),
        glsl: "OpenGL ES GLSL ES 3.20".to_owned(),
        robust_access: true,
        limits: vec![
            Limit {
                pname: 0x0D3A,
                values: LimitValues::Integer([16384, 16384]),
            },
            Limit {
                pname: 0x8D6B,
                values: LimitValues::Integer([i64::from(u32::MAX), 0]),
            },
            Limit {
                pname: 0x846E,
                values: LimitValues::Float([1.0, 255.0]),
            },
        ],
        precisions: vec![Precision {
            shader: ShaderKind::Fragment,
            precision: 0x8DF2,
            range: [127, 127],
            bits: 23,
        }],
        samples: vec![
            FormatSamples {
                format: RenderbufferFormat::Rgba8,
                counts: vec![8, 4, 2],
            },
            FormatSamples {
                format: RenderbufferFormat::Rgba32ui,
                counts: Vec::new(),
            },
        ],
        extensions: ExtensionSet::EMPTY
            .with(Extension::ColorBufferFloat)
            .with(Extension::CompressedTextureS3tc),
        max_anisotropy: 16.0,
    }
}

#[test]
#[allow(clippy::too_many_lines, reason = "one entry per message")]
fn every_message_round_trips() {
    let to_gpu = [
        ToGpu::Hello {
            version: 1,
            build_id: u64::MAX,
        },
        ToGpu::Open { channel: 3 },
        ToGpu::CreateContext {
            context: 1,
            attributes: ContextAttributes {
                alpha: false,
                depth: true,
                stencil: false,
                antialias: true,
                preserve_drawing_buffer: true,
            },
            width: 1280,
            height: 720,
        },
        ToGpu::Resize {
            context: 1,
            width: 1,
            height: 16384,
        },
        ToGpu::DestroyContext { context: 1 },
        ToGpu::Flush {
            buffer: 1,
            len: 1 << 20,
            sequence: 9,
        },
        ToGpu::Present {
            context: 1,
            sequence: 10,
        },
        ToGpu::Read {
            context: 1,
            sequence: 11,
            request: ReadRequest::Pixels {
                x: -1,
                y: 2,
                width: 3,
                height: 4,
                format: PixelFormat::Rgba,
                kind: PixelType::UnsignedByte,
                pack: PixelStore {
                    alignment: 8,
                    row_length: 9,
                    ..PixelStore::TIGHT
                },
                offset: 64,
            },
        },
        ToGpu::Read {
            context: 1,
            sequence: 12,
            request: ReadRequest::DrawingBuffer { offset: 0 },
        },
        ToGpu::Read {
            context: 1,
            sequence: 13,
            request: ReadRequest::Buffer {
                buffer: 4,
                source_offset: 2,
                len: 64 << 20,
                offset: 0,
            },
        },
        ToGpu::NewArea {
            area: Area::CommandBuffer(0),
            len: 1 << 20,
        },
        ToGpu::NewArea {
            area: Area::Transfer,
            len: 64 << 20,
        },
        ToGpu::NewArea {
            area: Area::Read,
            len: 1 << 20,
        },
    ];
    for message in to_gpu {
        let payload = message.encode().expect("encodes");
        assert!(payload.len() <= 64 << 10);
        assert_eq!(ToGpu::decode(message.kind(), &payload).ok(), Some(message));
    }
    let to_browser = [
        ToBrowser::Hello {
            version: 1,
            build_id: 7,
        },
        ToBrowser::Ready(Box::new(ready())),
        ToBrowser::ContextCreated {
            context: 1,
            result: Ok(()),
        },
        ToBrowser::ContextCreated {
            context: 2,
            result: Err("no memory".to_owned()),
        },
        ToBrowser::Consumed {
            buffer: 0,
            sequence: 3,
        },
        ToBrowser::Completed { sequence: 3 },
        ToBrowser::Presented {
            context: 1,
            sequence: 4,
        },
        ToBrowser::ReadDone {
            context: 1,
            sequence: 5,
            ok: false,
        },
        ToBrowser::Errors {
            context: 1,
            codes: vec![ErrorCode::OutOfMemory, ErrorCode::InvalidValue],
        },
        ToBrowser::ProgramFailed {
            context: 1,
            program: 2,
            shader_log: "é".repeat(15 << 10),
            link_log: "x".repeat(30 << 10),
        },
        ToBrowser::ContextLost {
            context: None,
            reason: LossReason::Guilty,
        },
        ToBrowser::ContextLost {
            context: Some(4),
            reason: LossReason::BadCommand,
        },
        ToBrowser::QueryResults {
            context: 2,
            results: (0..4096)
                .map(|i| QueryResult {
                    query: i + 1,
                    serial: u32::MAX - i,
                    value: i % 2,
                })
                .collect(),
        },
    ];
    for message in to_browser {
        let payload = message.encode().expect("encodes");
        assert!(payload.len() <= 64 << 10, "{}", payload.len());
        assert_eq!(
            ToBrowser::decode(message.kind(), &payload).ok(),
            Some(message)
        );
    }
    assert_eq!(swb_gpu_ipc::cut_log(&"é".repeat(20 << 10)).len(), 30 << 10);
    assert_eq!(
        swb_gpu_ipc::cut_log(&format!("a{}", "é".repeat(20 << 10))).len(),
        (30 << 10) - 1
    );
}

#[test]
#[allow(clippy::too_many_lines, reason = "one line per hostile case")]
fn hostile_messages_give_their_errors() {
    use Error as E;
    let gpu = |kind: u32, payload: Vec<u8>| ToGpu::decode(kind, &payload).err();
    let browser = |kind: u32, payload: Vec<u8>| ToBrowser::decode(kind, &payload).err();
    let ready_bytes = ToBrowser::Ready(Box::new(ready()))
        .encode()
        .expect("encodes");
    // The offset of the limit count: four texts and the boolean.
    let limits_at = [4 + 4, 4 + 8, 4 + 13, 4 + 22].iter().sum::<usize>() + 1;
    let with_limits = |entries: &[(u32, [u64; 2])]| {
        let mut bytes = ready_bytes[..limits_at].to_vec();
        bytes.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        for (pname, values) in entries {
            bytes.extend_from_slice(&pname.to_le_bytes());
            bytes.extend_from_slice(&values[0].to_le_bytes());
            bytes.extend_from_slice(&values[1].to_le_bytes());
        }
        // No precisions, no sample counts.
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes
    };
    // The offset of the sample format count: before the count, the two
    // formats of `ready` (8 bytes, 3 counts; 8 bytes, none) and the tail
    // (the extension bits and the largest anisotropy, 8 bytes each).
    let tail_at = ready_bytes.len() - 16;
    let samples_at = tail_at - (4 + 8 + 3 * 4 + 8);
    let with_samples = |entries: &[u32]| {
        let mut bytes = ready_bytes[..samples_at].to_vec();
        bytes.extend_from_slice(&words(entries));
        bytes.extend_from_slice(&ready_bytes[tail_at..]);
        bytes
    };
    let with_anisotropy = |value: f64| {
        let mut bytes = ready_bytes[..tail_at + 8].to_vec();
        bytes.extend_from_slice(&value.to_le_bytes());
        bytes
    };
    let cases: Vec<(&str, Option<Error>, Matcher)> = vec![
        ("an unknown kind", gpu(77, vec![]), |e| {
            matches!(e, E::UnknownMessage(77))
        }),
        (
            "a kind of the other direction",
            gpu(101, words(&[1, 0, 0])),
            |e| matches!(e, E::UnknownMessage(101)),
        ),
        (
            "a kind of the other direction back",
            browser(1, words(&[1, 0, 0])),
            |e| matches!(e, E::UnknownMessage(1)),
        ),
        ("a truncated hello", gpu(1, words(&[1, 0])), |e| {
            matches!(e, E::Truncated { .. })
        }),
        ("bytes after a hello", gpu(1, words(&[1, 0, 0, 0])), |e| {
            matches!(e, E::TrailingBytes(4))
        }),
        ("a context of width 0", gpu(3, words(&[1, 0, 0, 1])), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        (
            "a context over 16384",
            gpu(3, words(&[1, 0, 16385, 1])),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "unknown attribute bits",
            gpu(3, words(&[1, 1 << 5, 1, 1])),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        ("a resize of height 0", gpu(4, words(&[1, 1, 0])), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        (
            "command buffer 2",
            gpu(6, [vec![2], words(&[0, 0, 0])].concat()),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a flush over 1 MiB",
            gpu(6, [vec![0], words(&[(1 << 20) + 1, 0, 0])].concat()),
            |e| {
                matches!(
                    e,
                    E::OutOfRange {
                        what: "flush length",
                        ..
                    }
                )
            },
        ),
        (
            "an area tag",
            gpu(9, [vec![4], 1u64.to_le_bytes().to_vec()].concat()),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "a command buffer of 2 MiB",
            gpu(9, [vec![0], (2u64 << 20).to_le_bytes().to_vec()].concat()),
            |e| {
                matches!(
                    e,
                    E::OutOfRange {
                        what: "area size",
                        ..
                    }
                )
            },
        ),
        (
            "a transfer area of 3 MiB",
            gpu(9, [vec![2], (3u64 << 20).to_le_bytes().to_vec()].concat()),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a transfer area of 128 MiB",
            gpu(9, [vec![2], (128u64 << 20).to_le_bytes().to_vec()].concat()),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a read with an image height",
            gpu(
                8,
                [
                    words(&[1, 0, 0]),
                    vec![0],
                    words(&[0, 0, 1, 1, 0x1908, 0x1401, 4, 0, 2, 0, 0, 0]),
                    0u64.to_le_bytes().to_vec(),
                ]
                .concat(),
            ),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a read request tag",
            gpu(8, [words(&[1, 0, 0]), vec![5]].concat()),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "a buffer read of 0 bytes",
            gpu(
                8,
                [words(&[1, 0, 0]), vec![2], words(&[1]), vec![0; 24]].concat(),
            ),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a buffer read over 64 MiB",
            gpu(
                8,
                [
                    words(&[1, 0, 0]),
                    vec![2],
                    words(&[1]),
                    vec![0; 8],
                    ((64u64 << 20) + 1).to_le_bytes().to_vec(),
                    vec![0; 8],
                ]
                .concat(),
            ),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "an unknown limit",
            browser(102, with_limits(&[(0x86A3, [0, 0])])),
            |e| matches!(e, E::BadEnum { what: "limit", .. }),
        ),
        (
            "a limit twice",
            browser(102, with_limits(&[(0x0D33, [1, 0]), (0x0D33, [1, 0])])),
            |e| matches!(e, E::Duplicate("limit")),
        ),
        (
            "too many limits",
            browser(
                102,
                [ready_bytes[..limits_at].to_vec(), words(&[1000])].concat(),
            ),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a sample format twice",
            browser(102, with_samples(&[2, 0x8058, 0, 0x8058, 1, 4])),
            |e| matches!(e, E::Duplicate("sample format")),
        ),
        (
            "a sample format that no extension makes renderable (RGB16F)",
            browser(102, with_samples(&[1, 0x881B, 0])),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "an anisotropy that is not a number",
            browser(102, with_anisotropy(f64::NAN)),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a negative anisotropy",
            browser(102, with_anisotropy(-1.0)),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a Ready without its tail",
            browser(102, ready_bytes[..tail_at].to_vec()),
            |e| matches!(e, E::Truncated { .. }),
        ),
        (
            "17 sample counts",
            browser(102, with_samples(&[1, 0x8058, 17])),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "too many sample formats",
            browser(
                102,
                with_samples(&[RenderbufferFormat::ALL.len() as u32 + 1]),
            ),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        ("4097 query results", browser(111, words(&[1, 4097])), |e| {
            matches!(e, E::OutOfRange { .. })
        }),
        (
            "a truncated query result",
            browser(111, words(&[1, 2, 5, 1, 1, 6])),
            |e| matches!(e, E::Truncated { .. }),
        ),
        (
            "a renderer that is not UTF-8",
            browser(102, [words(&[1]), vec![0xff]].concat()),
            |e| matches!(e, E::BadText(_)),
        ),
        ("a renderer over 4 KiB", browser(102, words(&[4097])), |e| {
            matches!(e, E::TooLong { .. })
        }),
        (
            "a context result tag",
            browser(103, [words(&[1]), vec![2]].concat()),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        ("an error code", browser(108, words(&[1, 1, 0x0503])), |e| {
            matches!(e, E::BadEnum { .. })
        }),
        (
            "six error codes",
            browser(
                108,
                words(&[1, 6, 0x500, 0x500, 0x500, 0x500, 0x500, 0x500]),
            ),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
        (
            "a log over 30 KiB",
            browser(
                109,
                [
                    words(&[1, 2, (30 << 10) + 1]),
                    vec![b'a'; (30 << 10) + 1],
                    words(&[0]),
                ]
                .concat(),
            ),
            |e| matches!(e, E::TooLong { .. }),
        ),
        (
            "a loss reason",
            browser(110, [words(&[0]), vec![5]].concat()),
            |e| matches!(e, E::BadEnum { .. }),
        ),
        (
            "consumed buffer 2",
            browser(104, [vec![2], 0u64.to_le_bytes().to_vec()].concat()),
            |e| matches!(e, E::OutOfRange { .. }),
        ),
    ];
    for (name, error, expected) in cases {
        let error = error.unwrap_or_else(|| panic!("{name}: no error"));
        assert!(expected(&error), "{name}: {error:?}");
    }
    // The encoders refuse what the decoders would.
    let long = ToBrowser::ContextCreated {
        context: 1,
        result: Err("x".repeat(4097)),
    };
    assert!(long.encode().is_err());
    let log = ToBrowser::ProgramFailed {
        context: 1,
        program: 1,
        shader_log: "x".repeat(30 << 10 | 1),
        link_log: String::new(),
    };
    assert!(log.encode().is_err());
}
