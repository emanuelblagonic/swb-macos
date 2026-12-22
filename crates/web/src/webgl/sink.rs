//! Where the contexts of a page send their commands (ADR 0060 sections 2
//! and 3): the trait [`GpuSink`], which a page's `swb_gpu_ipc::Channel`
//! implements (M23 step 5a4 connects it), and [`Recorder`], which keeps the
//! commands in memory for the tests. The context validates every call
//! before it records it; the sink only carries what passed.
//!
//! [`HostBudget`] counts what all pages of one `GpuHost` allocate in the
//! driver and how many contexts they have (ADR 0060 section 6).

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use swb_gpu_ipc::{Channel, Command, ContextAttributes, Data, HostError, Ready};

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
    /// The number of flushes that carried records.
    pub flushes: u32,
    /// When true, `create_context` fails.
    pub refuse_contexts: bool,
    /// The contexts that are lost.
    pub lost: Vec<u32>,
    next_context: u32,
    pending: bool,
}

impl Recorder {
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
