//! The objects of Metal: the device, the pipelines, and the encoding of the
//! passes of a [`Plan`](super::plan::Plan).

use std::ptr::NonNull;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLBlendFactor, MTLBlitCommandEncoder, MTLBuffer, MTLClearColor, MTLCommandBuffer,
    MTLCommandEncoder, MTLCommandQueue, MTLCreateSystemDefaultDevice, MTLDevice, MTLGPUFamily,
    MTLLibrary, MTLLoadAction, MTLOrigin, MTLPixelFormat, MTLPrimitiveType,
    MTLRenderCommandEncoder, MTLRenderPassDescriptor, MTLRenderPipelineDescriptor,
    MTLRenderPipelineState, MTLScissorRect, MTLSize, MTLStoreAction, MTLTexture, MTLViewport,
};

use super::CompositorError;
use super::memory::Slot;
use super::picture::PixelArea;
use super::plan::{Draw, DrawPass, FilterPass, Pass};

pub(super) type Device = ProtocolObject<dyn MTLDevice>;
pub(super) type Texture = Retained<ProtocolObject<dyn MTLTexture>>;
pub(super) type Buffer = Retained<ProtocolObject<dyn MTLBuffer>>;
pub(super) type Commands = Retained<ProtocolObject<dyn MTLCommandBuffer>>;
type Pipeline = Retained<ProtocolObject<dyn MTLRenderPipelineState>>;
type Encoder = Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>;

/// The format of the target and of the surfaces of groups.
pub(super) const TARGET_FORMAT: MTLPixelFormat = MTLPixelFormat::BGRA8Unorm;

/// The format of the results of filters: a blur in two passes with 8 bits would
/// round twice.
pub(super) const FILTER_FORMAT: MTLPixelFormat = MTLPixelFormat::RGBA16Float;

const SHADERS: &str = include_str!("shaders.metal");

const TRANSPARENT: MTLClearColor = MTLClearColor {
    red: 0.0,
    green: 0.0,
    blue: 0.0,
    alpha: 0.0,
};

/// The device and what is made once for it.
#[derive(Debug)]
pub(super) struct Gpu {
    pub(super) device: Retained<Device>,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    quad: Pipeline,
    colors: Pipeline,
    blur: Pipeline,
}

/// The data of a plan, where the shaders read it.
#[derive(Debug)]
pub(super) struct Data {
    pub(super) quads: Slot,
    pub(super) boxes: Slot,
    pub(super) steps: Slot,
}

/// Px of a buffer that go to a texture.
#[derive(Debug)]
pub(super) struct Upload {
    pub(super) from: Slot,
    pub(super) to: Texture,
    pub(super) at: PixelArea,
}

impl Gpu {
    pub(super) fn new() -> Result<Gpu, CompositorError> {
        let device = MTLCreateSystemDefaultDevice().ok_or(CompositorError::NoDevice)?;
        let queue = device.newCommandQueue().ok_or(CompositorError::NoDevice)?;
        let library = device
            .newLibraryWithSource_options_error(&NSString::from_str(SHADERS), None)
            .map_err(|e| CompositorError::Shaders(e.localizedDescription().to_string()))?;
        let make = |vertex, fragment, format, blend| {
            pipeline(&device, &library, [vertex, fragment], format, blend)
        };
        Ok(Gpu {
            quad: make("quad_vertex", "quad_fragment", TARGET_FORMAT, true)?,
            colors: make("pass_vertex", "colors_fragment", FILTER_FORMAT, false)?,
            blur: make("pass_vertex", "blur_fragment", FILTER_FORMAT, false)?,
            queue,
            device,
        })
    }

    /// The longest side of a texture (Metal Feature Set Tables).
    pub(super) fn max_side(&self) -> u32 {
        if self.device.supportsFamily(MTLGPUFamily::Mac2) {
            16_384
        } else {
            8192
        }
    }

    pub(super) fn commands(&self) -> Result<Commands, CompositorError> {
        self.queue.commandBuffer().ok_or_else(no_encoder)
    }

    /// Encodes the passes in order.
    pub(super) fn draw(
        &self,
        commands: &Commands,
        passes: &[Pass],
        data: &Data,
    ) -> Result<(), CompositorError> {
        for pass in passes {
            match pass {
                Pass::Draw(pass) => self.draw_pass(commands, pass, data)?,
                Pass::Filter(pass) => self.filter_pass(commands, pass, data)?,
            }
        }
        Ok(())
    }

    fn draw_pass(
        &self,
        commands: &Commands,
        pass: &DrawPass,
        data: &Data,
    ) -> Result<(), CompositorError> {
        let load = pass.clear.map_or(Load::Keep, |c| {
            Load::Clear(MTLClearColor {
                red: c[0],
                green: c[1],
                blue: c[2],
                alpha: c[3],
            })
        });
        let encoder = render(commands, &pass.target, load)?;
        encoder.setRenderPipelineState(&self.quad);
        // SAFETY: the slot holds the quads of the plan; the shader reads only
        // those that are drawn.
        unsafe {
            encoder.setVertexBuffer_offset_atIndex(Some(&data.quads.buffer), data.quads.offset, 0);
        };
        for (index, slot) in [&data.quads, &data.boxes, &data.steps]
            .into_iter()
            .enumerate()
        {
            fragment_slot(&encoder, slot, index);
        }
        let mut last: Option<&Draw> = None;
        for draw in &pass.draws {
            if last.is_none_or(|l| l.scissor != draw.scissor) {
                let [left, top, right, bottom] = draw.scissor;
                encoder.setScissorRect(MTLScissorRect {
                    x: left as usize,
                    y: top as usize,
                    width: (right - left) as usize,
                    height: (bottom - top) as usize,
                });
            }
            if last.is_none_or(|l| l.texture != draw.texture) {
                fragment_texture(&encoder, &draw.texture);
            }
            // SAFETY: the quad with this number is in the buffer.
            unsafe {
                encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                    MTLPrimitiveType::TriangleStrip,
                    0,
                    4,
                    1,
                    draw.quad,
                );
            };
            last = Some(draw);
        }
        encoder.endEncoding();
        Ok(())
    }

    fn filter_pass(
        &self,
        commands: &Commands,
        pass: &FilterPass,
        data: &Data,
    ) -> Result<(), CompositorError> {
        let encoder = render(commands, &pass.target, Load::Ignore)?;
        encoder.setRenderPipelineState(if pass.blur { &self.blur } else { &self.colors });
        encoder.setViewport(MTLViewport {
            originX: 0.0,
            originY: 0.0,
            width: f64::from(pass.size.0),
            height: f64::from(pass.size.1),
            znear: 0.0,
            zfar: 1.0,
        });
        let bytes = NonNull::from(&pass.words);
        // SAFETY: `bytes` points to that many bytes, which Metal copies; they
        // have the layout of `Pass` in the shaders.
        unsafe {
            encoder.setFragmentBytes_length_atIndex(bytes.cast(), size_of_val(&pass.words), 0);
        };
        fragment_slot(&encoder, &data.steps, 2);
        fragment_texture(&encoder, &pass.source);
        // SAFETY: the vertex shader makes the three corners without a buffer.
        unsafe {
            encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::Triangle, 0, 3);
        };
        encoder.endEncoding();
        Ok(())
    }
}

/// What a pass does with the old pixels of its target.
#[derive(Clone, Copy)]
enum Load {
    Clear(MTLClearColor),
    Keep,
    /// Every pixel that is used later is drawn.
    Ignore,
}

/// Starts a pass that draws to `target`.
fn render(commands: &Commands, target: &Texture, load: Load) -> Result<Encoder, CompositorError> {
    let pass = MTLRenderPassDescriptor::renderPassDescriptor();
    // SAFETY: a pass has more than one color attachment.
    let color = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
    color.setTexture(Some(target));
    color.setStoreAction(MTLStoreAction::Store);
    color.setLoadAction(match load {
        Load::Clear(value) => {
            color.setClearColor(value);
            MTLLoadAction::Clear
        }
        Load::Keep => MTLLoadAction::Load,
        Load::Ignore => MTLLoadAction::DontCare,
    });
    commands
        .renderCommandEncoderWithDescriptor(&pass)
        .ok_or_else(no_encoder)
}

fn fragment_slot(encoder: &Encoder, slot: &Slot, index: usize) {
    // SAFETY: the slot holds the data of the plan for this index; the shaders
    // read only the elements that the plan names.
    unsafe {
        encoder.setFragmentBuffer_offset_atIndex(Some(&slot.buffer), slot.offset, index);
    };
}

fn fragment_texture(encoder: &Encoder, texture: &Texture) {
    // SAFETY: a 2D texture for the only texture argument of the shaders. The
    // command buffer keeps it.
    unsafe { encoder.setFragmentTexture_atIndex(Some(texture), 0) };
}

fn pipeline(
    device: &Device,
    library: &ProtocolObject<dyn MTLLibrary>,
    [vertex, fragment]: [&str; 2],
    format: MTLPixelFormat,
    blend: bool,
) -> Result<Pipeline, CompositorError> {
    let function = |name: &str| {
        library
            .newFunctionWithName(&NSString::from_str(name))
            .ok_or_else(|| CompositorError::Shaders(format!("no function {name}")))
    };
    let descriptor = MTLRenderPipelineDescriptor::new();
    let (vertex, fragment) = (function(vertex)?, function(fragment)?);
    descriptor.setVertexFunction(Some(&vertex));
    descriptor.setFragmentFunction(Some(&fragment));
    // SAFETY: a pipeline has more than one color attachment.
    let color = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
    color.setPixelFormat(format);
    if blend {
        // Source over with premultiplied colors.
        color.setBlendingEnabled(true);
        color.setSourceRGBBlendFactor(MTLBlendFactor::One);
        color.setSourceAlphaBlendFactor(MTLBlendFactor::One);
        color.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
        color.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    }
    device
        .newRenderPipelineStateWithDescriptor_error(&descriptor)
        .map_err(|e| CompositorError::Shaders(e.localizedDescription().to_string()))
}

/// Makes the textures transparent.
pub(super) fn clear(commands: &Commands, textures: &[Texture]) -> Result<(), CompositorError> {
    for texture in textures {
        render(commands, texture, Load::Clear(TRANSPARENT))?.endEncoding();
    }
    Ok(())
}

/// Copies px to textures, in order.
pub(super) fn upload(commands: &Commands, uploads: &[Upload]) -> Result<(), CompositorError> {
    if uploads.is_empty() {
        return Ok(());
    }
    let encoder = commands.blitCommandEncoder().ok_or_else(no_encoder)?;
    for Upload { from, to, at } in uploads {
        let row = at.width as usize * 4;
        // SAFETY: the slot holds the rows of the area without space between
        // them, and `Compositor::write` checked that the area is inside the
        // texture, which has 4 bytes for each px.
        unsafe {
            encoder.copyFromBuffer_sourceOffset_sourceBytesPerRow_sourceBytesPerImage_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                &from.buffer,
                from.offset,
                row,
                row * at.height as usize,
                size_of(at.width, at.height),
                to,
                0,
                0,
                MTLOrigin { x: at.x as usize, y: at.y as usize, z: 0 },
            );
        };
    }
    encoder.endEncoding();
    Ok(())
}

/// Copies the first `size` px of `texture` to a new buffer, rows without
/// padding.
pub(super) fn read_back(
    device: &Device,
    commands: &Commands,
    texture: &Texture,
    size: (u32, u32),
) -> Result<Buffer, CompositorError> {
    let row = size.0 as usize * 4;
    let len = row * size.1 as usize;
    let options = objc2_metal::MTLResourceOptions::StorageModeShared;
    let buffer = device
        .newBufferWithLength_options(len, options)
        .ok_or(CompositorError::NoMemory(size.0, size.1))?;
    let encoder = commands.blitCommandEncoder().ok_or_else(no_encoder)?;
    // SAFETY: the texture has at least `size` px of 4 bytes, and the buffer has
    // that many bytes.
    unsafe {
        encoder.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage(
            texture,
            0,
            0,
            MTLOrigin { x: 0, y: 0, z: 0 },
            size_of(size.0, size.1),
            &buffer,
            0,
            row,
            len,
        );
    };
    encoder.endEncoding();
    Ok(buffer)
}

/// The bytes of a buffer that the graphics card has finished.
pub(super) fn bytes_of(buffer: &Buffer) -> Vec<u8> {
    let base = buffer.contents().cast::<u8>();
    // SAFETY: the buffer has `length` bytes in shared memory, and no command
    // that writes it is running (the callers wait for it).
    unsafe { std::slice::from_raw_parts(base.as_ptr(), buffer.length()) }.to_vec()
}

fn size_of(width: u32, height: u32) -> MTLSize {
    MTLSize {
        width: width as usize,
        height: height as usize,
        depth: 1,
    }
}

fn no_encoder() -> CompositorError {
    CompositorError::Failed("no command encoder".to_owned())
}
