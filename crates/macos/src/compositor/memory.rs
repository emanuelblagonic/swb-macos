//! The memory of the compositor: buffers that the CPU writes and the graphics
//! card reads ([`Staging`]), and the surfaces of groups and filters ([`Pool`]).

use std::ptr;

use objc2_metal::{
    MTLBuffer, MTLDevice, MTLPixelFormat, MTLResourceOptions, MTLStorageMode, MTLTextureDescriptor,
    MTLTextureUsage,
};

use super::gpu::{Buffer, Device, Texture};

/// The size of a chunk is a multiple of this.
const CHUNK: usize = 1 << 20;

/// The most bytes of chunks that wait to be used again.
const MAX_FREE: usize = 64 << 20;

/// Every slot starts at a multiple of this (what a constant buffer needs on
/// all graphics cards).
const ALIGN: usize = 256;

/// The sides of the surfaces are multiples of this, so that a box that changes
/// its size a little keeps its surface.
const SIDE_STEP: u32 = 64;

/// A surface that no frame used for so many frames is freed.
const KEEP_FRAMES: u64 = 4;

/// A buffer that is filled from the start.
#[derive(Debug)]
pub(super) struct Chunk {
    buffer: Buffer,
    size: usize,
    used: usize,
}

/// A place in a buffer.
#[derive(Clone, Debug)]
pub(super) struct Slot {
    pub(super) buffer: Buffer,
    pub(super) offset: usize,
}

/// What the CPU wrote and the graphics card has not read yet.
#[derive(Debug, Default)]
pub(super) struct Staging {
    open: Vec<Chunk>,
    free: Vec<Chunk>,
}

impl Staging {
    /// Copies `bytes` to a new slot. `None` if there is no memory.
    pub(super) fn bytes(&mut self, device: &Device, bytes: &[u8]) -> Option<Slot> {
        self.rows(device, bytes, bytes.len().max(1), bytes.len(), 1)
    }

    /// Copies `rows` rows of `len` bytes, which are `stride` bytes apart, to a
    /// new slot without space between them.
    pub(super) fn rows(
        &mut self,
        device: &Device,
        bytes: &[u8],
        stride: usize,
        len: usize,
        rows: usize,
    ) -> Option<Slot> {
        let size = len.checked_mul(rows)?;
        let chunk = self.chunk(device, size)?;
        let offset = chunk.used;
        chunk.used = (offset + size).next_multiple_of(ALIGN).min(chunk.size);
        for (k, row) in bytes.chunks(stride).take(rows).enumerate() {
            copy(chunk, offset + k * len, row.get(..len)?);
        }
        Some(Slot {
            buffer: chunk.buffer.clone(),
            offset,
        })
    }

    /// An open chunk with `size` free bytes.
    fn chunk(&mut self, device: &Device, size: usize) -> Option<&mut Chunk> {
        let fits = |c: &Chunk| c.size - c.used >= size;
        if !self.open.last().is_some_and(fits) {
            let chunk = match self.free.iter().position(fits) {
                Some(k) => self.free.swap_remove(k),
                None => new_chunk(device, size)?,
            };
            self.open.push(chunk);
        }
        self.open.last_mut()
    }

    /// The bytes that wait for a command buffer.
    pub(super) fn waiting(&self) -> usize {
        self.open.iter().map(|c| c.used).sum()
    }

    /// Takes the chunks that the next command buffer reads. They come back
    /// with [`Staging::give_back`] when it is finished.
    pub(super) fn take(&mut self) -> Vec<Chunk> {
        std::mem::take(&mut self.open)
    }

    /// Takes chunks that the graphics card does not read any more.
    pub(super) fn give_back(&mut self, chunks: Vec<Chunk>) {
        for mut chunk in chunks {
            let free: usize = self.free.iter().map(|c| c.size).sum();
            if free + chunk.size <= MAX_FREE {
                chunk.used = 0;
                self.free.push(chunk);
            }
        }
    }
}

fn new_chunk(device: &Device, size: usize) -> Option<Chunk> {
    let size = size.max(1).checked_next_multiple_of(CHUNK)?;
    let options =
        MTLResourceOptions::StorageModeShared | MTLResourceOptions::CPUCacheModeWriteCombined;
    let buffer = device.newBufferWithLength_options(size, options)?;
    Some(Chunk {
        buffer,
        size,
        used: 0,
    })
}

/// Writes `bytes` at `offset` of a chunk.
fn copy(chunk: &Chunk, offset: usize, bytes: &[u8]) {
    let end = offset.checked_add(bytes.len());
    assert!(
        end.is_some_and(|end| end <= chunk.size),
        "a slot is inside its chunk"
    );
    let base = chunk.buffer.contents().cast::<u8>();
    // SAFETY: the buffer has `size` bytes and `offset` is inside (checked
    // above).
    let to = unsafe { base.add(offset) };
    // SAFETY: `bytes` and the `bytes.len()` bytes at `to` are valid and do not
    // overlap. The graphics card does not read the chunk: it was given back
    // after the last command buffer that reads it, and the bytes of this slot
    // are not yet part of a command.
    unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), to.as_ptr(), bytes.len()) };
}

/// A new texture that shaders read and passes draw to, only for the graphics
/// card. Its contents are undefined.
pub(super) fn new_texture(
    device: &Device,
    format: MTLPixelFormat,
    size: (u32, u32),
) -> Option<Texture> {
    let (width, height) = (size.0 as usize, size.1 as usize);
    // SAFETY: the callers check that the size is not 0 and not above the
    // limit of the device.
    let descriptor = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            format, width, height, false,
        )
    };
    descriptor.setUsage(MTLTextureUsage::ShaderRead | MTLTextureUsage::RenderTarget);
    descriptor.setStorageMode(MTLStorageMode::Private);
    device.newTextureWithDescriptor(&descriptor)
}

/// A surface of a group or of a filter. It can be larger than what is drawn.
#[derive(Clone, Debug)]
pub(super) struct Surface {
    pub(super) texture: Texture,
    pub(super) size: (u32, u32),
    format: MTLPixelFormat,
}

impl Surface {
    pub(super) fn pixels(&self) -> u64 {
        u64::from(self.size.0) * u64::from(self.size.1)
    }
}

/// The surfaces that no pass needs, kept for the next ones.
#[derive(Debug, Default)]
pub(super) struct Pool {
    /// With the frame that used it last.
    free: Vec<(Surface, u64)>,
    frame: u64,
}

impl Pool {
    /// A surface of at least `size` px. Its contents are undefined. `None` if
    /// there is no memory.
    pub(super) fn take(
        &mut self,
        device: &Device,
        format: MTLPixelFormat,
        size: (u32, u32),
        max_side: u32,
    ) -> Option<Surface> {
        let side = |v: u32| v.max(1).next_multiple_of(SIDE_STEP).min(max_side);
        let size = (side(size.0), side(size.1));
        let same = |(s, _): &(Surface, u64)| s.size == size && s.format == format;
        // The one that was used last, so that one too many gets old.
        if let Some(k) = self.free.iter().rposition(same) {
            return Some(self.free.remove(k).0);
        }
        Some(Surface {
            texture: new_texture(device, format, size)?,
            size,
            format,
        })
    }

    /// Takes a surface back that no later pass reads. A pass that comes after
    /// may draw to it at once: the passes run in order.
    pub(super) fn give_back(&mut self, surface: Surface) {
        self.free.push((surface, self.frame));
    }

    /// Frees the surfaces that the last frames did not use.
    pub(super) fn end_frame(&mut self) {
        self.frame += 1;
        let frame = self.frame;
        self.free.retain(|(_, used)| used + KEEP_FRAMES >= frame);
    }

    /// How many surfaces are kept.
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.free.len()
    }
}
