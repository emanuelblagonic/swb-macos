//! Where the contexts of a page send their commands (ADR 0060 sections 2
//! and 3): the trait [`GpuSink`], which a page's `swb_gpu_ipc::Channel`
//! implements (one per page, from the engine's GPU host),
//! and [`Recorder`], which keeps the commands in memory for the tests. The
//! context validates every call before it records it; the sink only
//! carries what passed.
//!
//! [`HostBudget`] counts what all pages of one `GpuHost` allocate in the
//! driver and how many contexts they have (ADR 0060 section 6).

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use swb_gpu_ipc::{
    Channel, Command, ContextAttributes, Data, Event, HostError, ReadRequest, Ready,
};

/// The GPU process as a page's contexts see it: one sink per page, shared
/// by its contexts. The methods are those of `swb_gpu_ipc::Channel`.
pub trait GpuSink {
    /// The driver's strings and limits; `None` if the sink has none (a
    /// recorder without them): the contexts then report swb's caps.
    fn ready(&mut self) -> Result<Option<Arc<Ready>>, HostError>;
    /// Makes a context with a drawing buffer of `width` x `height` (each 1
    /// to 16384); gives its id.
    fn create_context(
        &mut self,
        attributes: ContextAttributes,
        width: u32,
        height: u32,
    ) -> Result<u32, HostError>;
    /// A new size of the drawing buffer of `context`.
    fn resize(&mut self, context: u32, width: u32, height: u32) -> Result<(), HostError>;
    /// Ends `context`.
    fn destroy_context(&mut self, context: u32) -> Result<(), HostError>;
    /// Appends the record of `command` for `context`.
    fn record(&mut self, context: u32, command: &Command<'_>) -> Result<(), HostError>;
    /// Puts `bytes` (over 64 KiB, at most 64 MiB) where the next flush
    /// carries them; gives the reference for a record.
    fn transfer(&mut self, bytes: &[u8]) -> Result<Data<'static>, HostError>;
    /// Sends the recorded commands (the end of a task).
    fn flush(&mut self) -> Result<(), HostError>;
    /// True if `context` is lost (its GPU process ended).
    fn is_lost(&self, context: u32) -> bool;
    /// Step 1 of a present (ADR 0060 section 4): sends the records and asks
    /// for the frame of `context`; gives the sequence number for
    /// [`GpuSink::wait_presented`], or `None` if the sink makes no frames
    /// (the default).
    fn present(&mut self, context: u32) -> Result<Option<u64>, HostError> {
        let _ = context;
        Ok(None)
    }
    /// Waits for the present `sequence` of `context`.
    fn wait_presented(&mut self, context: u32, sequence: u64) -> Result<(), HostError> {
        let _ = (context, sequence);
        Ok(())
    }
    /// Copies the frame of the last present of `context` (RGBA, top row
    /// first, as drawn) into `out`, which has its size.
    fn read_frame(&self, context: u32, out: &mut [u8]) -> Result<(), HostError> {
        let _ = out;
        Err(HostError::NoContext(context))
    }
    /// Sends the records and reads the drawing buffer of `context` as it is
    /// now (`len` = width x height x 4 bytes, RGBA, top row first, as
    /// drawn): a read of the canvas.
    fn read_drawing_buffer(&mut self, context: u32, len: u64) -> Result<Vec<u8>, HostError> {
        let _ = len;
        Err(HostError::NoContext(context))
    }
    /// Sends the records and runs `readPixels` of `request` in `context`
    /// (`len` is the bytes that the request's size, format, type and pack
    /// parameters need, at most 64 MiB): the pixels as the driver gives
    /// them, the bottom row first.
    fn read_pixels(
        &mut self,
        context: u32,
        request: ReadRequest,
        len: u64,
    ) -> Result<Vec<u8>, HostError> {
        let _ = (request, len);
        Err(HostError::NoContext(context))
    }
    /// Sends the records and reads `len` bytes (at most 64 MiB) from
    /// `offset` of the buffer `buffer` of `context` (`getBufferSubData`).
    fn read_buffer(
        &mut self,
        context: u32,
        buffer: u32,
        offset: u64,
        len: u64,
    ) -> Result<Vec<u8>, HostError> {
        let _ = (buffer, offset, len);
        Err(HostError::NoContext(context))
    }
    /// What the GPU process reported since the last call (losses, errors,
    /// rejected programs, completed flushes, query results), without
    /// waiting.
    fn poll(&mut self) -> Vec<Event> {
        Vec::new()
    }
    /// The sequence number of the newest flush (`None` before the first);
    /// its `Completed` comes from [`GpuSink::poll`].
    fn last_flush(&self) -> Option<u64> {
        None
    }
    /// The number of the connection to the GPU process that the sequence
    /// numbers of [`GpuSink::last_flush`] belong to (`None` without one):
    /// a new process starts them again at 1.
    fn link_generation(&self) -> Option<u64> {
        None
    }
    /// Waits until the flush `sequence` completed (its `Completed` stays
    /// for the next [`GpuSink::poll`]).
    fn wait_completed(&mut self, sequence: u64) -> Result<(), HostError> {
        let _ = sequence;
        Ok(())
    }
    /// False once the page may not restore a lost context (it was blamed
    /// too often, or WebGL is off for the session).
    fn restore_allowed(&self) -> bool {
        true
    }
}

impl GpuSink for Channel {
    fn ready(&mut self) -> Result<Option<Arc<Ready>>, HostError> {
        Channel::ready(self).map(Some)
    }

    fn create_context(
        &mut self,
        attributes: ContextAttributes,
        width: u32,
        height: u32,
    ) -> Result<u32, HostError> {
        Channel::create_context(self, attributes, width, height)
    }

    fn resize(&mut self, context: u32, width: u32, height: u32) -> Result<(), HostError> {
        Channel::resize(self, context, width, height)
    }

    fn destroy_context(&mut self, context: u32) -> Result<(), HostError> {
        Channel::destroy_context(self, context)
    }

    fn record(&mut self, context: u32, command: &Command<'_>) -> Result<(), HostError> {
        Channel::record(self, context, command)
    }

    fn transfer(&mut self, bytes: &[u8]) -> Result<Data<'static>, HostError> {
        Channel::transfer(self, bytes)
    }

    fn flush(&mut self) -> Result<(), HostError> {
        Channel::flush(self).map(drop)
    }

    fn is_lost(&self, context: u32) -> bool {
        Channel::is_lost(self, context)
    }

    fn present(&mut self, context: u32) -> Result<Option<u64>, HostError> {
        Channel::present(self, context).map(Some)
    }

    fn wait_presented(&mut self, context: u32, sequence: u64) -> Result<(), HostError> {
        Channel::wait_presented(self, context, sequence)
    }

    fn read_frame(&self, context: u32, out: &mut [u8]) -> Result<(), HostError> {
        Channel::read_frame(self, context, out)
    }

    fn read_drawing_buffer(&mut self, context: u32, len: u64) -> Result<Vec<u8>, HostError> {
        Channel::read(self, context, ReadRequest::DrawingBuffer { offset: 0 }, len)
    }

    fn read_pixels(
        &mut self,
        context: u32,
        request: ReadRequest,
        len: u64,
    ) -> Result<Vec<u8>, HostError> {
        Channel::read(self, context, request, len)
    }

    fn read_buffer(
        &mut self,
        context: u32,
        buffer: u32,
        offset: u64,
        len: u64,
    ) -> Result<Vec<u8>, HostError> {
        let request = ReadRequest::Buffer {
            buffer,
            source_offset: offset,
            len,
            offset: 0,
        };
        Channel::read(self, context, request, len)
    }

    fn poll(&mut self) -> Vec<Event> {
        Channel::poll(self)
    }

    fn last_flush(&self) -> Option<u64> {
        Channel::last_flush(self)
    }

    fn link_generation(&self) -> Option<u64> {
        Channel::link_generation(self)
    }

    fn wait_completed(&mut self, sequence: u64) -> Result<(), HostError> {
        Channel::wait_completed(self, sequence)
    }

    fn restore_allowed(&self) -> bool {
        self.webgl_allowed()
    }
}

/// A sink that keeps everything in memory: the tests' GPU process.
#[derive(Debug, Default)]
pub struct Recorder {
    /// The `Ready` that [`GpuSink::ready`] gives.
    pub ready: Option<Arc<Ready>>,
    /// The records: the context and the command's `Debug` text.
    pub commands: Vec<(u32, String)>,
    /// The bytes of the transfers, one after the other.
    pub transferred: Vec<u8>,
    /// The contexts that exist, with their sizes.
    pub contexts: Vec<(u32, u32, u32)>,
    /// The resizes, in order: the context and its new size. Each gives the
    /// context a new, cleared drawing buffer.
    pub resizes: Vec<(u32, u32, u32)>,
    /// The number of flushes that carried records.
    pub flushes: u32,
    /// When true, `create_context` fails.
    pub refuse_contexts: bool,
    /// The contexts that are lost.
    pub lost: Vec<u32>,
    /// The contexts whose frame was asked for, in order.
    pub presents: Vec<u32>,
    /// The color of every pixel of the recorder's frames and reads (RGBA
    /// as drawn).
    pub pixel: [u8; 4],
    /// What [`GpuSink::poll`] gives next (a test's reports of the GPU
    /// process).
    pub events: Vec<Event>,
    next_context: u32,
    pending: bool,
    /// The newest flush whose `Completed` [`GpuSink::poll`] gave.
    completed: u32,
    generation: u64,
}

impl Recorder {
    /// A new GPU process: the flush sequence starts again at 1.
    #[cfg(test)]
    pub(crate) fn restart_process(&mut self) {
        self.generation += 1;
        self.flushes = 0;
        self.completed = 0;
        self.pending = false;
    }

    /// The `Debug` texts of the records of `context`.
    pub fn commands_of(&self, context: u32) -> Vec<String> {
        self.commands
            .iter()
            .filter(|(c, _)| *c == context)
            .map(|(_, text)| text.clone())
            .collect()
    }
}

impl GpuSink for Recorder {
    fn ready(&mut self) -> Result<Option<Arc<Ready>>, HostError> {
        Ok(self.ready.clone())
    }

    fn create_context(
        &mut self,
        attributes: ContextAttributes,
        width: u32,
        height: u32,
    ) -> Result<u32, HostError> {
        let _ = attributes;
        if self.refuse_contexts {
            return Err(HostError::ContextFailed("refused by the recorder".into()));
        }
        self.next_context += 1;
        self.contexts.push((self.next_context, width, height));
        Ok(self.next_context)
    }

    fn resize(&mut self, context: u32, width: u32, height: u32) -> Result<(), HostError> {
        if let Some(entry) = self.contexts.iter_mut().find(|c| c.0 == context) {
            *entry = (context, width, height);
        }
        self.resizes.push((context, width, height));
        Ok(())
    }

    fn destroy_context(&mut self, context: u32) -> Result<(), HostError> {
        self.contexts.retain(|c| c.0 != context);
        Ok(())
    }

    fn record(&mut self, context: u32, command: &Command<'_>) -> Result<(), HostError> {
        if self.lost.contains(&context) {
            return Ok(());
        }
        self.pending = true;
        self.commands.push((context, format!("{command:?}")));
        Ok(())
    }

    fn transfer(&mut self, bytes: &[u8]) -> Result<Data<'static>, HostError> {
        let offset = self.transferred.len() as u64;
        self.transferred.extend_from_slice(bytes);
        Ok(Data::Transfer {
            offset,
            len: bytes.len() as u64,
        })
    }

    fn flush(&mut self) -> Result<(), HostError> {
        if std::mem::take(&mut self.pending) {
            self.flushes += 1;
        }
        Ok(())
    }

    fn is_lost(&self, context: u32) -> bool {
        self.lost.contains(&context)
    }

    fn present(&mut self, context: u32) -> Result<Option<u64>, HostError> {
        if self.lost.contains(&context) || !self.contexts.iter().any(|c| c.0 == context) {
            return Err(HostError::NoContext(context));
        }
        self.flush()?;
        self.presents.push(context);
        Ok(Some(self.presents.len() as u64))
    }

    fn read_frame(&self, context: u32, out: &mut [u8]) -> Result<(), HostError> {
        if self.lost.contains(&context) {
            return Err(HostError::NoContext(context));
        }
        for pixel in out.as_chunks_mut::<4>().0 {
            *pixel = self.pixel;
        }
        Ok(())
    }

    fn read_drawing_buffer(&mut self, context: u32, len: u64) -> Result<Vec<u8>, HostError> {
        if self.lost.contains(&context) {
            return Err(HostError::NoContext(context));
        }
        self.flush()?;
        let mut out = vec![0; usize::try_from(len).unwrap_or(0)];
        self.read_frame(context, &mut out)?;
        Ok(out)
    }

    fn read_pixels(
        &mut self,
        context: u32,
        request: ReadRequest,
        len: u64,
    ) -> Result<Vec<u8>, HostError> {
        let _ = request;
        self.read_drawing_buffer(context, len)
    }

    /// Zeros: the recorder keeps no buffer contents (the GPU process tests
    /// check the bytes).
    fn read_buffer(
        &mut self,
        context: u32,
        buffer: u32,
        offset: u64,
        len: u64,
    ) -> Result<Vec<u8>, HostError> {
        let _ = (buffer, offset);
        if self.lost.contains(&context) {
            return Err(HostError::NoContext(context));
        }
        self.flush()?;
        Ok(vec![0; usize::try_from(len).unwrap_or(0)])
    }

    /// The test's events, then the `Completed` of the newest flush: the
    /// recorder's flushes complete at the next poll.
    fn poll(&mut self) -> Vec<Event> {
        let mut events = std::mem::take(&mut self.events);
        if self.flushes > self.completed {
            self.completed = self.flushes;
            events.push(Event::Completed {
                sequence: u64::from(self.flushes),
            });
        }
        events
    }

    fn last_flush(&self) -> Option<u64> {
        (self.flushes > 0).then_some(u64::from(self.flushes))
    }

    fn link_generation(&self) -> Option<u64> {
        Some(self.generation)
    }

    fn restore_allowed(&self) -> bool {
        !self.refuse_contexts
    }
}

/// The bytes that all contexts of one `GpuHost` allocate in the driver and
/// their number (ADR 0060 section 6: at most 2 GiB and 32 contexts). The
/// engine makes one per `GpuHost` and gives it to each page with the page's
/// sink.
#[derive(Debug, Default)]
pub struct HostBudget {
    bytes: AtomicU64,
    contexts: AtomicU32,
}

impl HostBudget {
    /// The bytes that the host's contexts hold.
    pub fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }

    /// The live contexts of the host.
    pub fn contexts(&self) -> u32 {
        self.contexts.load(Ordering::Relaxed)
    }

    /// Adds `bytes` if the total stays at most `limit`.
    pub(crate) fn charge(&self, bytes: u64, limit: u64) -> bool {
        self.bytes
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |held| {
                held.checked_add(bytes).filter(|&total| total <= limit)
            })
            .is_ok()
    }

    /// Gives `bytes` back.
    pub(crate) fn refund(&self, bytes: u64) {
        let _ = self
            .bytes
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |held| {
                Some(held.saturating_sub(bytes))
            });
    }

    /// Counts a new context.
    pub(crate) fn context_made(&self) {
        self.contexts.fetch_add(1, Ordering::Relaxed);
    }

    /// Counts a context that ended.
    pub(crate) fn context_ended(&self) {
        let _ = self
            .contexts
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                Some(n.saturating_sub(1))
            });
    }
}
