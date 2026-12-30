//! Draws the frames of a window with Metal (ADR 0187).
//!
//! The engine draws the page into textures on the CPU, only where something
//! changed. A [`Compositor`] holds the textures and puts them together for each
//! frame: scrolling, transforms, opacity, clips, blurred backdrops. It knows
//! nothing of pages: it draws [`Picture`]s, plain data.
//!
//! - `picture`: the data.
//! - `plan`: the passes of a frame, with `geometry` (where the quads lie) and
//!   `filter` (the passes of a backdrop).
//! - `gpu`: the objects of Metal and the encoding; `shaders.metal`: the shaders,
//!   compiled when a compositor starts.
//! - `memory`: the buffers and surfaces.
//! - `window`: the layer.
//!
//! **Writes.** [`Compositor::write`] copies the px to a buffer. The next command
//! buffer copies them to the texture before it draws. So a frame that is still
//! being drawn keeps the old px, and nothing waits for the graphics card.

mod filter;
mod geometry;
mod gpu;
mod memory;
mod picture;
mod plan;
#[cfg(test)]
mod tests;
mod window;

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use objc2::rc::autoreleasepool;
use objc2_metal::{MTLCommandBuffer, MTLCommandBufferStatus, MTLPixelFormat};
use objc2_quartz_core::CAMetalDrawable;
use raw_window_handle::HasWindowHandle;

use gpu::{Commands, Data, Gpu, TARGET_FORMAT, Texture, Upload};
use memory::{Chunk, Pool, Staging};
use plan::{Planner, Tile};
use window::Window;

pub use picture::{
    Backdrop, Clip, ColorStep, FilterStep, MAX_ROUNDED, Picture, PixelArea, Quad, RoundedBox, Step,
    TargetArea, TextureId,
};

/// When the writes that wait for a frame have so many bytes, they go to the
/// graphics card without one.
const MAX_WAITING: usize = 64 << 20;

/// The most command buffers with only writes that run at the same time.
const MAX_WRITERS: usize = 3;

/// Why there is no compositor, texture or frame.
#[derive(Debug, thiserror::Error)]
pub enum CompositorError {
    /// The caller is not the main thread.
    #[error("the window is only usable from the main thread")]
    NotMainThread,
    /// The window has no `AppKit` view.
    #[error("the window has no view")]
    NoView,
    /// The compositor was made without a window.
    #[error("the compositor has no window")]
    NoWindow,
    /// The machine has no graphics card for Metal.
    #[error("no Metal device")]
    NoDevice,
    /// The driver does not accept the shaders.
    #[error("the shaders do not compile: {0}")]
    Shaders(String),
    /// A texture or frame without px, or larger than [`Compositor::max_side`].
    #[error("a size of {0} x {1} pixels is not possible")]
    BadSize(u32, u32),
    /// The system gave no memory for a surface of this size.
    #[error("no memory for {0} x {1} pixels")]
    NoMemory(u32, u32),
    /// The window server still holds all drawables. The frame was not drawn; a
    /// later one can be.
    #[error("the window takes no frame now")]
    Busy,
    /// The graphics card failed. The textures may be wrong: make a new
    /// compositor, or draw without one.
    #[error("the graphics card failed: {0}")]
    Failed(String),
}

/// A command buffer that the graphics card has not finished.
struct Running {
    commands: Commands,
    /// What it reads.
    chunks: Vec<Chunk>,
    /// A frame, not only writes.
    frame: bool,
}

/// Draws frames with Metal.
pub struct Compositor {
    window: Option<Window>,
    gpu: Gpu,
    tiles: HashMap<TextureId, Tile>,
    pool: Pool,
    staging: Staging,
    /// Textures to make transparent before `uploads`.
    clears: Vec<Texture>,
    cleared_bytes: usize,
    uploads: Vec<Upload>,
    /// In the order of the commits.
    running: VecDeque<Running>,
    gpu_time: Option<Duration>,
    /// After a failure all frames fail.
    failure: Option<String>,
}

impl std::fmt::Debug for Compositor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Compositor")
            .field("textures", &self.tiles.len())
            .field("running", &self.running.len())
            .field("failure", &self.failure)
            .finish_non_exhaustive()
    }
}

impl Compositor {
    /// Puts a layer over the view of `window`. Drop it before the window; that
    /// removes the layer. `wake` runs on a thread of the compositor when the window
    /// can take the next frame ([`Compositor::ready`]).
    pub fn new(
        window: &impl HasWindowHandle,
        wake: Box<dyn Fn() + Send>,
    ) -> Result<Compositor, CompositorError> {
        autoreleasepool(|_| {
            let mut compositor = Compositor::offscreen()?;
            compositor.window = Some(Window::new(window, &compositor.gpu.device, wake)?);
            Ok(compositor)
        })
    }

    /// Without a window, for [`Compositor::pixels`].
    pub fn offscreen() -> Result<Compositor, CompositorError> {
        Ok(Compositor {
            window: None,
            gpu: autoreleasepool(|_| Gpu::new())?,
            tiles: HashMap::new(),
            pool: Pool::default(),
            staging: Staging::default(),
            clears: Vec::new(),
            cleared_bytes: 0,
            uploads: Vec::new(),
            running: VecDeque::new(),
            gpu_time: None,
            failure: None,
        })
    }

    /// The longest side of a texture and of a frame.
    pub fn max_side(&self) -> u32 {
        self.gpu.max_side()
    }

    /// The time between two pictures of the display that has the window.
    pub fn set_refresh(&mut self, interval: Duration) {
        if let Some(window) = &mut self.window {
            window.set_refresh(interval);
        }
    }

    /// True if [`Compositor::present`] does not wait for the window server. If
    /// not, a frame would only be drawn to be late.
    pub fn ready(&mut self) -> bool {
        autoreleasepool(|_| self.window.as_mut().is_none_or(Window::ready))
    }

    /// Makes the texture `id` of premultiplied RGBA8 px, transparent at first.
    /// It replaces one with this name.
    pub fn create(
        &mut self,
        id: TextureId,
        width: u32,
        height: u32,
    ) -> Result<(), CompositorError> {
        self.tiles.remove(&id);
        let size = (width, height);
        self.check_size(size)?;
        let format = MTLPixelFormat::RGBA8Unorm;
        let texture = autoreleasepool(|_| memory::new_texture(&self.gpu.device, format, size))
            .ok_or(CompositorError::NoMemory(width, height))?;
        let tile = Tile {
            texture,
            size,
            fresh: true,
        };
        self.tiles.insert(id, tile);
        Ok(())
    }

    /// Writes a rectangle of a texture. `pixels` has `stride` bytes for each
    /// row; the last row may be shorter. A rectangle that is not inside the
    /// texture, or too few px, write nothing.
    ///
    /// The next frame shows the new px. A frame that is still being drawn keeps
    /// the old ones.
    pub fn write(&mut self, id: TextureId, at: PixelArea, pixels: &[u8], stride: usize) {
        let Some(tile) = self.tiles.get_mut(&id) else {
            log::warn!("compositor: a write to the unknown texture {id}");
            return;
        };
        if !fits(at, tile.size, pixels.len(), stride) {
            log::warn!("compositor: {at:?} does not fit in texture {id}");
            return;
        }
        let row = at.width as usize * 4;
        let rows = at.height as usize;
        let slot = self
            .staging
            .rows(&self.gpu.device, pixels, stride, row, rows);
        let Some(from) = slot else {
            self.failure = Some("no memory for the px of a texture".to_owned());
            return;
        };
        if tile.fresh {
            tile.fresh = false;
            if (at.width, at.height) != tile.size {
                self.clears.push(tile.texture.clone());
                self.cleared_bytes += tile.size.0 as usize * tile.size.1 as usize * 4;
            }
        }
        self.uploads.push(Upload {
            from,
            to: tile.texture.clone(),
            at,
        });
        if self.staging.waiting() + self.cleared_bytes > MAX_WAITING
            && let Err(error) = autoreleasepool(|_| self.send_writes())
        {
            self.failure = Some(error.to_string());
        }
    }

    /// Removes a texture. Frames that are still being drawn keep it.
    pub fn remove(&mut self, id: TextureId) {
        self.tiles.remove(&id);
    }

    /// Shows a frame in the window. It does not wait for the graphics card, and
    /// for the window server at most 50 ms ([`CompositorError::Busy`]).
    pub fn present(&mut self, frame: &Picture) -> Result<(), CompositorError> {
        autoreleasepool(|_| {
            self.check_size(frame.size)?;
            self.collect()?;
            let window = self.window.as_mut().ok_or(CompositorError::NoWindow)?;
            let drawable = window.drawable(frame.size)?;
            let commands = self.gpu.commands()?;
            self.encode(&commands, frame, &drawable.texture(), frame.size)?;
            if let Some(window) = &mut self.window {
                window.show(&commands, &drawable, frame.size);
            }
            self.committed(commands, true);
            Ok(())
        })
    }

    /// The px of a frame (premultiplied RGBA8, rows without padding). Waits for
    /// the graphics card.
    pub fn pixels(&mut self, frame: &Picture) -> Result<Vec<u8>, CompositorError> {
        autoreleasepool(|_| {
            let size = frame.size;
            self.check_size(size)?;
            self.collect()?;
            let target = self
                .pool
                .take(&self.gpu.device, TARGET_FORMAT, size, self.gpu.max_side())
                .ok_or(CompositorError::NoMemory(size.0, size.1))?;
            let commands = self.gpu.commands()?;
            self.encode(&commands, frame, &target.texture, target.size)?;
            let buffer = gpu::read_back(&self.gpu.device, &commands, &target.texture, size)?;
            commands.commit();
            self.pool.give_back(target);
            self.committed(commands.clone(), true);
            commands.waitUntilCompleted();
            self.collect()?;
            let mut pixels = gpu::bytes_of(&buffer);
            for px in pixels.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
            Ok(pixels)
        })
    }

    /// How long the graphics card worked on the last finished frame.
    pub fn gpu_time(&self) -> Option<Duration> {
        let finished =
            |r: &&Running| r.frame && r.commands.status() == MTLCommandBufferStatus::Completed;
        let last = self.running.iter().rev().find(finished);
        last.map_or(self.gpu_time, |r| Some(time_of(&r.commands)))
    }

    fn check_size(&self, (width, height): (u32, u32)) -> Result<(), CompositorError> {
        let good = 1..=self.max_side();
        if good.contains(&width) && good.contains(&height) {
            Ok(())
        } else {
            Err(CompositorError::BadSize(width, height))
        }
    }

    /// Encodes the writes that wait and the passes of `frame`.
    fn encode(
        &mut self,
        commands: &Commands,
        frame: &Picture,
        target: &Texture,
        target_size: (u32, u32),
    ) -> Result<(), CompositorError> {
        let max_side = self.gpu.max_side();
        let device = &self.gpu.device;
        let plan = Planner::plan(
            device,
            &mut self.pool,
            &self.tiles,
            max_side,
            frame,
            target,
            target_size,
        );
        self.pool.end_frame();
        let plan = plan?;
        let mut slot = |bytes: &[u8]| {
            // Metal wants a buffer also where a shader reads nothing.
            let bytes = if bytes.is_empty() { &[0; 256] } else { bytes };
            let slot = self.staging.bytes(device, bytes);
            slot.ok_or(CompositorError::NoMemory(frame.size.0, frame.size.1))
        };
        let data = Data {
            quads: slot(&plan.quads)?,
            boxes: slot(&plan.boxes)?,
            steps: slot(&plan.steps)?,
        };
        self.encode_writes(commands)?;
        let drawn = self.gpu.draw(commands, &plan.passes, &data);
        // The writes are lost with the command buffer.
        drawn.inspect_err(|e| self.failure = Some(e.to_string()))
    }

    /// Encodes the writes that wait.
    fn encode_writes(&mut self, commands: &Commands) -> Result<(), CompositorError> {
        let clears = std::mem::take(&mut self.clears);
        let uploads = std::mem::take(&mut self.uploads);
        self.cleared_bytes = 0;
        gpu::clear(commands, &clears)
            .and_then(|()| gpu::upload(commands, &uploads))
            .inspect_err(|e| self.failure = Some(e.to_string()))
    }

    /// Sends the writes since the last frame to the graphics card, if there are any.
    ///
    /// # Errors
    ///
    /// The graphics card takes no commands.
    pub fn flush(&mut self) -> Result<(), CompositorError> {
        if self.uploads.is_empty() && self.clears.is_empty() {
            return Ok(());
        }
        autoreleasepool(|_| self.send_writes())
    }

    /// Sends the writes to the graphics card without a frame.
    fn send_writes(&mut self) -> Result<(), CompositorError> {
        let commands = self.gpu.commands()?;
        self.encode_writes(&commands)?;
        commands.commit();
        self.committed(commands, false);
        let writers = self.running.iter().filter(|r| !r.frame);
        if writers.clone().count() > MAX_WRITERS
            && let Some(first) = writers.clone().next()
        {
            first.commands.waitUntilCompleted();
        }
        self.collect()
    }

    /// Keeps what a committed command buffer reads until it is finished.
    fn committed(&mut self, commands: Commands, frame: bool) {
        self.running.push_back(Running {
            commands,
            chunks: self.staging.take(),
            frame,
        });
    }

    /// Takes the memory of the finished command buffers back.
    fn collect(&mut self) -> Result<(), CompositorError> {
        while let Some(first) = self.running.front() {
            let status = first.commands.status();
            if status == MTLCommandBufferStatus::Error {
                let error = first.commands.error();
                let text = error.map(|e| e.localizedDescription().to_string());
                self.failure = Some(text.unwrap_or_default());
            } else if status != MTLCommandBufferStatus::Completed {
                break;
            } else if first.frame {
                self.gpu_time = Some(time_of(&first.commands));
            }
            if let Some(first) = self.running.pop_front() {
                self.staging.give_back(first.chunks);
            }
        }
        match &self.failure {
            Some(text) => Err(CompositorError::Failed(text.clone())),
            None => Ok(()),
        }
    }
}

/// How long the graphics card worked on a finished command buffer.
fn time_of(commands: &Commands) -> Duration {
    let seconds = commands.GPUEndTime() - commands.GPUStartTime();
    Duration::try_from_secs_f64(seconds).unwrap_or_default()
}

/// True if the area is inside a texture of `size` px and `len` bytes hold its
/// rows.
fn fits(at: PixelArea, size: (u32, u32), len: usize, stride: usize) -> bool {
    let inside = |start: u32, extent: u32, side: u32| {
        extent > 0 && start.checked_add(extent).is_some_and(|end| end <= side)
    };
    let row = at.width as usize * 4;
    inside(at.x, at.width, size.0)
        && inside(at.y, at.height, size.1)
        && stride >= row
        && (at.height as usize - 1)
            .checked_mul(stride)
            .and_then(|v| v.checked_add(row))
            .is_some_and(|needed| needed <= len)
}
