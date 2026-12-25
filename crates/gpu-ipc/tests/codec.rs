//! The command and message codecs (ADR 0060 section 11): every command and
//! message round-trips. The hostile input is in `codec_hostile.rs`.

use swb_gpu_ipc::{
    Area, Attachment, AttribType, BlendEquation, BlendFactor, BufferSource, BufferTarget,
    BufferUsage, Capability, ClearValue, ColorBuffer, Command, CompareFunc, ContextAttributes,
    Data, Decoder, DrawMode, Encoder, Error, ErrorCode, Face, FramebufferTarget, FrontFace,
    HintMode, HintTarget, ImageTarget, IndexType, InternalFormat, LossReason, Message, PixelFormat,
    PixelStore, PixelType, QueryResult, QueryTarget, ReadRequest, RenderbufferFormat, ShaderKind,
    SizedFormat, StencilAction, TextureImageTarget, TextureParameter, TextureTarget, ToBrowser,
    ToGpu, UniformValues, UnsizedFormat, Vec4Value,
};

mod common;

use common::{initial_ids, ready};

const PIXELS: [u8; 16] = [7; 16];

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
