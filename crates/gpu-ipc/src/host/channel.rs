//! One page's channel to the GPU process (ADR 0060 sections 2, 3 and 5).
//!
//! The channel connects at its first need: a socket of its own (its child
//! end travels to the GPU process with `Open`), two command buffers of
//! [`COMMAND_BUFFER_SIZE`] bytes, and on demand a transfer area and a read
//! area. Records go into an [`Encoder`] in private memory; a flush writes
//! them into the free command buffer with one `write_at` and sends `Flush`.
//! The GPU process answers `Consumed` when it ran the records (the buffer
//! and the transfer data of the flush are free again) and `Completed` when
//! the driver finished them (its fence signaled).
//!
//! Every message that asks for a reply has a deadline (the host's), and
//! every send has a timeout (the time left to the earliest deadline, or
//! the deadline). A wait ends at the earliest deadline;
//! [`Channel::poll`] handles the messages that are there and checks the
//! deadlines without waiting. A passed deadline, a send that times out, a
//! malformed message or the end of the socket ends the process
//! ([`GpuHost::process_ended`]): every context of the channel is lost
//! ([`Event::ContextLost`] with [`Loss::ProcessEnded`]). The host assigns
//! the blame (see the module docs of `host`): the channel publishes its
//! oldest outstanding request in its [`PageInfo`], also after it was
//! dropped. A page blamed [`PAGE_BLAME_LIMIT`] times gets no new context.
//! The channel of a worker shares the blame of its page
//! ([`Channel::of_page`]).

use std::collections::{HashMap, VecDeque};
use std::os::fd::BorrowedFd;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::Error;
use crate::command::{Command, Data, Encoder, MAX_TEXTURE_SIZE};
use crate::enums::ErrorCode;
#[cfg(not(target_os = "macos"))]
use crate::host::wire::receive_until;
use crate::host::wire::{MESSAGE_TIMEOUT, Receive, end_cause, send_within, try_receive};
use crate::host::{
    ChannelSlot, Connection, EndCause, GpuHost, HostError, PAGE_BLAME_LIMIT, PageAccount,
    SharedPage, lock_page,
};
use crate::message::{
    Area, ContextAttributes, LossReason, Message, QueryResult, ReadRequest, Ready, ToBrowser, ToGpu,
};
use crate::shared::{AREA_MAX, COMMAND_BUFFER_SIZE, SharedFile, area_size, frame_image_size};

// macOS: the browser keeps the peer's end of a channel socket for a while.
#[cfg(target_os = "macos")]
#[path = "../mac/channel.rs"]
mod mac;

/// What a page learns from its channel between tasks.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The driver finished the commands of the flush `sequence`.
    Completed {
        /// The flush.
        sequence: u64,
    },
    /// The driver raised these errors after commands of the context.
    Errors {
        /// The context.
        context: u32,
        /// The codes.
        codes: Vec<ErrorCode>,
    },
    /// The driver rejected a program that the checker accepted.
    ProgramFailed {
        /// The context.
        context: u32,
        /// The program's id.
        program: u32,
        /// The failing shader's log ("" if every shader compiled).
        shader_log: String,
        /// The program's link log.
        link_log: String,
    },
    /// The context is lost.
    ContextLost {
        /// The context.
        context: u32,
        /// Why.
        loss: Loss,
    },
    /// The results of queries of the context that ended in a flush (before
    /// the flush's `Completed`).
    QueryResults {
        /// The context.
        context: u32,
        /// The results.
        results: Vec<QueryResult>,
    },
}

/// The most bytes that the events without a request ([`Events::push_unasked`]) may have when the
/// page did not take them yet.
const MAX_UNASKED: usize = 16 << 20;

/// The events that the page has not taken yet.
#[derive(Debug, Default)]
struct Events {
    queue: VecDeque<Event>,
    /// About the bytes of the events without a request.
    unasked: usize,
}

impl Events {
    /// An event that the page's requests bound: a reply, or the loss of a context.
    fn push(&mut self, event: Event) {
        self.queue.push_back(event);
    }

    /// An event that the process sends when it likes, with `bytes` bytes of data. False if too
    /// many wait: the process floods the page.
    fn push_unasked(&mut self, event: Event, bytes: usize) -> bool {
        self.unasked = self
            .unasked
            .saturating_add(bytes)
            .saturating_add(size_of::<Event>());
        if self.unasked > MAX_UNASKED {
            return false;
        }
        self.queue.push_back(event);
        true
    }

    fn take(&mut self) -> Vec<Event> {
        self.unasked = 0;
        self.queue.drain(..).collect()
    }
}

/// Why a context was lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loss {
    /// The GPU process lost it (the driver's reason, or a bad record).
    Gpu(LossReason),
    /// The GPU process ended (a crash, a passed deadline, a reset); a new
    /// context works on a new process while [`Channel::webgl_allowed`].
    ProcessEnded,
}

/// A reply that the channel waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reply {
    Consumed(u8, u64),
    Completed(u64),
    Presented(u32, u64),
    ReadDone(u32, u64),
    Created(u32),
}

/// A reply and when it is due.
#[derive(Clone, Copy, Debug)]
struct Pending {
    reply: Reply,
    due: Instant,
}

/// A context of the link.
#[derive(Debug)]
struct LinkContext {
    frame: SharedFile,
    lost: bool,
}

/// The records after which a page that still draws gives them to a GPU
/// process that has nothing to do ([`Channel::flush_early`]). Only on macOS:
/// it was not measured elsewhere.
const EARLY_FLUSH: Option<usize> = if cfg!(target_os = "macos") {
    Some(64 * 1024)
} else {
    None
};

/// The connection to one GPU process.
struct Link {
    generation: u64,
    /// The page's state that the host reads (see [`Link::publish`]).
    info: SharedPage,
    /// The host's deadline.
    deadline: Duration,
    socket: UnixStream,
    /// macOS: the GPU process's end of `socket`, until its first message
    /// arrives (`mac/channel.rs`).
    #[cfg(target_os = "macos")]
    peer_end: Option<UnixStream>,
    ready: Arc<Ready>,
    buffers: [SharedFile; 2],
    /// The flush whose records a buffer holds until `Consumed`.
    in_use: [Option<u64>; 2],
    /// The buffer of the next flush.
    next_buffer: usize,
    encoder: Encoder,
    /// The length of the encoder at the next look for an early flush.
    early_at: usize,
    /// The context of the last record in the encoder.
    current: Option<u32>,
    next_sequence: u64,
    /// The sequence number of the newest flush (0: none yet).
    last_flush: u64,
    transfer: Option<SharedFile>,
    transfer_used: u64,
    read: Option<SharedFile>,
    contexts: HashMap<u32, LinkContext>,
    pending: Vec<Pending>,
    created: HashMap<u32, Result<(), String>>,
    presented: HashMap<u32, u64>,
    reads: HashMap<(u32, u64), bool>,
    /// The link's place in the counts of connected channels.
    _slot: ChannelSlot,
}

/// How the channel saw its process end.
#[derive(Clone, Copy, Debug)]
enum End {
    Deadline,
    Crashed,
}

/// One page's channel; see the module docs.
pub struct Channel {
    host: GpuHost,
    page: u64,
    /// The blame of the page and the number of its workers' channels.
    account: PageAccount,
    /// What the host knows of the channel.
    info: SharedPage,
    next_context: u32,
    link: Option<Link>,
    events: Events,
}

impl std::fmt::Debug for Channel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Channel")
            .field("page", &self.page)
            .field("blame", &self.blame_count())
            .field("connected", &self.link.is_some())
            .finish_non_exhaustive()
    }
}

impl Channel {
    /// A channel of a new page on `host`; it connects at its first need.
    pub fn new(host: &GpuHost) -> Channel {
        Channel::with_account(host, &PageAccount::default(), false)
    }

    /// The channel of a worker of the page with `account` on `host`: it
    /// shares the blame of the page, and it counts among the channels of
    /// the page's workers.
    pub fn of_page(host: &GpuHost, account: &PageAccount) -> Channel {
        Channel::with_account(host, account, true)
    }

    fn with_account(host: &GpuHost, account: &PageAccount, worker: bool) -> Channel {
        let (page, info) = host.new_page(account.clone(), worker);
        Channel {
            host: host.clone(),
            page,
            account: account.clone(),
            info,
            next_context: 1,
            link: None,
            events: Events::default(),
        }
    }

    /// The account of the channel's page, for the channels of its workers
    /// ([`Channel::of_page`]).
    pub fn account(&self) -> PageAccount {
        self.account.clone()
    }

    /// How often the page was blamed for an end of the GPU process.
    pub fn blame_count(&self) -> u32 {
        self.account.blame()
    }

    /// False once the page was blamed [`PAGE_BLAME_LIMIT`] times or WebGL
    /// is off for the session: no new context, no restore.
    pub fn webgl_allowed(&self) -> bool {
        self.blame_count() < PAGE_BLAME_LIMIT && self.host.disabled().is_none()
    }

    /// What the GPU process reported in `Ready` (connects if needed).
    pub fn ready(&mut self) -> Result<Arc<Ready>, HostError> {
        Ok(Arc::clone(&self.link()?.ready))
    }

    /// True if `context` is not a live context of the channel.
    pub fn is_lost(&self, context: u32) -> bool {
        self.link
            .as_ref()
            .and_then(|l| l.contexts.get(&context))
            .is_none_or(|c| c.lost)
    }

    /// The connected link; connects first if there is none.
    fn link(&mut self) -> Result<&mut Link, HostError> {
        if self.link.is_none() {
            let blame = self.blame_count();
            if blame >= PAGE_BLAME_LIMIT {
                return Err(HostError::PageBlamed(blame));
            }
            let connection = self.host.connect(self.page, &self.info)?;
            let generation = connection.generation;
            let link = Link::open(connection, self.host.deadline())?;
            if let Err(error) = link.announce_buffers() {
                log::debug!("a send to the GPU process failed: {error}");
                self.host.process_ended(generation, end_cause(&error));
                return Err(HostError::ProcessEnded);
            }
            self.link = Some(link);
        }
        self.link.as_mut().ok_or(HostError::ProcessEnded)
    }

    /// Makes a context with a drawing buffer of `width` x `height` (1 to
    /// 16384 each; the browser chose the size, ADR 0060 section 4) and
    /// waits for the GPU process's answer. Gives the context's id.
    pub fn create_context(
        &mut self,
        attributes: ContextAttributes,
        width: u32,
        height: u32,
    ) -> Result<u32, HostError> {
        let blame = self.blame_count();
        if blame >= PAGE_BLAME_LIMIT {
            return Err(HostError::PageBlamed(blame));
        }
        check_size(width, height)?;
        let context = self.next_context;
        let frame = SharedFile::create("swb-webgl-frame", frame_image_size(width, height))?;
        let message = ToGpu::CreateContext {
            context,
            attributes,
            width,
            height,
        };
        // Ids are never reused while the channel lives; 0 means "all".
        self.next_context = self.next_context.wrapping_add(1).max(1);
        let link = self.link()?;
        link.add_pending(Reply::Created(context));
        let sent = link.send_msg(&message, &[frame.fd()]);
        link.contexts
            .insert(context, LinkContext { frame, lost: false });
        self.sent(sent)?;
        self.wait_for(|l| l.created.contains_key(&context))?;
        let link = self.link.as_mut().ok_or(HostError::ProcessEnded)?;
        match link.created.remove(&context) {
            Some(Ok(())) => Ok(context),
            Some(Err(reason)) => {
                link.contexts.remove(&context);
                Err(HostError::ContextFailed(reason))
            }
            None => Err(HostError::ProcessEnded),
        }
    }

    /// A new size of the context's drawing buffer, with a new frame image
    /// file; the records before it run at the old size.
    pub fn resize(&mut self, context: u32, width: u32, height: u32) -> Result<(), HostError> {
        self.live(context)?;
        check_size(width, height)?;
        self.flush()?;
        let frame = SharedFile::create("swb-webgl-frame", frame_image_size(width, height))?;
        let link = self.link.as_mut().ok_or(HostError::ProcessEnded)?;
        let message = ToGpu::Resize {
            context,
            width,
            height,
        };
        let sent = link.send_msg(&message, &[frame.fd()]);
        if let Some(c) = link.contexts.get_mut(&context) {
            c.frame = frame;
        }
        self.sent(sent)
    }

    /// Ends a context (after the records before it).
    pub fn destroy_context(&mut self, context: u32) -> Result<(), HostError> {
        if self
            .link
            .as_ref()
            .is_none_or(|l| !l.contexts.contains_key(&context))
        {
            return Ok(());
        }
        self.flush()?;
        let link = self.link.as_mut().ok_or(HostError::ProcessEnded)?;
        link.contexts.remove(&context);
        if link.current == Some(context) {
            link.current = None;
        }
        let sent = link.send_msg(&ToGpu::DestroyContext { context }, &[]);
        self.sent(sent)
    }

    /// An error if `context` is not live.
    fn live(&self, context: u32) -> Result<(), HostError> {
        if self.is_lost(context) {
            return Err(HostError::NoContext(context));
        }
        Ok(())
    }

    /// Appends the record of `command` for `context`; flushes first if the
    /// command buffer is full. A record for a lost context is dropped.
    pub fn record(&mut self, context: u32, command: &Command<'_>) -> Result<(), HostError> {
        if self.is_lost(context) {
            return Ok(());
        }
        for _ in 0..2 {
            let link = self.link.as_mut().ok_or(HostError::ProcessEnded)?;
            let result = link.push(context, command);
            match result {
                Err(Error::Full) if !link.encoder.is_empty() => {
                    self.flush()?;
                }
                other => {
                    other?;
                    return self.flush_early();
                }
            }
        }
        Err(HostError::Protocol(Error::Full))
    }

    /// Flushes in the middle of a frame when there are many records and the
    /// GPU process finished all it had: it draws the first part while the
    /// script makes the rest. (Without it the GPU process waits for the
    /// script, then the page waits for the GPU process.) Never waits, and
    /// leaves the two flushes of [`Channel::flush`] to the end of the frame.
    fn flush_early(&mut self) -> Result<(), HostError> {
        let (Some(step), Some(link)) = (EARLY_FLUSH, self.link.as_mut()) else {
            return Ok(());
        };
        let len = link.encoder.bytes().len();
        if len < link.early_at {
            return Ok(());
        }
        link.early_at = len + step;
        self.read_ready()?;
        let idle = self.link.as_ref().is_some_and(|link| {
            link.in_use.iter().all(Option::is_none)
                && !link
                    .pending
                    .iter()
                    .any(|p| matches!(p.reply, Reply::Completed(_)))
        });
        if idle {
            self.flush()?;
        }
        Ok(())
    }

    /// Puts `bytes` (up to 64 MiB) into the transfer area for a record of
    /// the next flush. When the area has no room, the channel flushes and
    /// waits until the GPU process ran every flush (their transfer data is
    /// then free), and grows the area if it is too small.
    pub fn transfer(&mut self, bytes: &[u8]) -> Result<Data<'static>, HostError> {
        let len = bytes.len() as u64;
        if len > AREA_MAX {
            return Err(HostError::Protocol(Error::TooLong {
                what: "transfer data",
                len,
                max: AREA_MAX,
            }));
        }
        let link = self.link()?;
        let size = link.transfer.as_ref().map_or(0, SharedFile::len);
        if link.transfer_used + len > size {
            self.flush()?;
            self.wait_for(|l| l.in_use.iter().all(Option::is_none))?;
            let link = self.link.as_mut().ok_or(HostError::ProcessEnded)?;
            link.transfer_used = 0;
            if size < len {
                let file = SharedFile::create("swb-webgl-transfer", area_size(len))?;
                let message = ToGpu::NewArea {
                    area: Area::Transfer,
                    len: file.len(),
                };
                let sent = link.send_msg(&message, &[file.fd()]);
                link.transfer = Some(file);
                self.sent(sent)?;
            }
        }
        let link = self.link.as_mut().ok_or(HostError::ProcessEnded)?;
        let file = link.transfer.as_ref().ok_or(HostError::ProcessEnded)?;
        let offset = link.transfer_used;
        file.write_at(offset, bytes)?;
        // Each piece starts at a multiple of 16 bytes.
        link.transfer_used = (offset + len).next_multiple_of(16);
        Ok(Data::Transfer { offset, len })
    }

    /// Sends the recorded commands (nothing if there are none); gives the
    /// flush's sequence number. At most two flushes wait for `Completed`;
    /// a third waits for the oldest (ADR 0060 section 3).
    pub fn flush(&mut self) -> Result<Option<u64>, HostError> {
        let Some(link) = self.link.as_ref() else {
            return Ok(None);
        };
        if link.encoder.is_empty() {
            return Ok(None);
        }
        let completing: Vec<u64> = link
            .pending
            .iter()
            .filter_map(|p| match p.reply {
                Reply::Completed(sequence) => Some(sequence),
                _ => None,
            })
            .collect();
        if completing.len() >= 2 {
            let oldest = completing.iter().min().copied().unwrap_or(0);
            self.wait_for(|l| !l.awaits(Reply::Completed(oldest)))?;
        }
        let buffer = self.link.as_ref().map_or(0, |l| l.next_buffer);
        self.wait_for(|l| l.in_use[buffer].is_none())?;
        let link = self.link.as_mut().ok_or(HostError::ProcessEnded)?;
        link.buffers[buffer].write_at(0, link.encoder.bytes())?;
        let sequence = link.next_sequence;
        link.next_sequence += 1;
        link.last_flush = sequence;
        let message = ToGpu::Flush {
            buffer: buffer as u8,
            len: link.encoder.bytes().len() as u32,
            sequence,
        };
        link.encoder.clear();
        link.early_at = EARLY_FLUSH.unwrap_or(usize::MAX);
        link.current = None;
        link.in_use[buffer] = Some(sequence);
        link.next_buffer = 1 - buffer;
        link.add_pending(Reply::Consumed(buffer as u8, sequence));
        link.add_pending(Reply::Completed(sequence));
        let sent = link.send_msg(&message, &[]);
        self.sent(sent)?;
        Ok(Some(sequence))
    }

    /// The sequence number of the newest flush of the channel's current
    /// GPU process (`None` before the first).
    pub fn last_flush(&self) -> Option<u64> {
        self.link.as_ref().map(|l| l.last_flush).filter(|&s| s > 0)
    }

    /// The number of the channel's current connection to a GPU process
    /// (`None` without one); the sequence numbers of its flushes restart
    /// with each new process.
    pub fn link_generation(&self) -> Option<u64> {
        self.link.as_ref().map(|l| l.generation)
    }

    /// Waits until the flush `sequence` completed.
    pub fn wait_completed(&mut self, sequence: u64) -> Result<(), HostError> {
        self.wait_for(|l| !l.awaits(Reply::Completed(sequence)))
    }

    /// Flushes and asks the GPU process to present the context's drawing
    /// buffer into its frame image (ADR 0060 section 4); gives the
    /// sequence number for [`Channel::wait_presented`].
    pub fn present(&mut self, context: u32) -> Result<u64, HostError> {
        self.read_ready()?;
        self.live(context)?;
        self.flush()?;
        self.request(Reply::Presented(context, 0), |sequence| ToGpu::Present {
            context,
            sequence,
        })
    }

    /// Waits for the present `sequence` of the context.
    pub fn wait_presented(&mut self, context: u32, sequence: u64) -> Result<(), HostError> {
        self.wait_for(|l| l.presented.get(&context).is_some_and(|&s| s >= sequence))
    }

    /// Copies the context's frame image (width x height x 4 bytes, RGBA,
    /// top row first) into `out`, which has its size.
    pub fn read_frame(&self, context: u32, out: &mut [u8]) -> Result<(), HostError> {
        let frame = self
            .link
            .as_ref()
            .and_then(|l| l.contexts.get(&context))
            .filter(|c| !c.lost)
            .map(|c| &c.frame)
            .ok_or(HostError::NoContext(context))?;
        if out.len() as u64 != frame.len() {
            return Err(HostError::Protocol(Error::OutsideArea {
                offset: 0,
                len: out.len() as u64,
                area: frame.len(),
            }));
        }
        frame.read_at(0, out)?;
        Ok(())
    }

    /// Flushes, reads into the read area and waits: `readPixels`
    /// (`len` is the bytes that its size, format, type and pack
    /// parameters need), the drawing buffer (`len` is width x height x
    /// 4) or a buffer's bytes (`getBufferSubData`, the request's length). The
    /// request's offset is replaced by 0. At most 64 MiB.
    pub fn read(
        &mut self,
        context: u32,
        request: ReadRequest,
        len: u64,
    ) -> Result<Vec<u8>, HostError> {
        self.live(context)?;
        if len == 0 || len > AREA_MAX {
            return Err(HostError::Protocol(Error::OutOfRange {
                what: "read size",
                value: len,
            }));
        }
        self.flush()?;
        let link = self.link.as_mut().ok_or(HostError::ProcessEnded)?;
        if link.read.as_ref().is_none_or(|f| f.len() < len) {
            let file = SharedFile::create("swb-webgl-read", area_size(len))?;
            let message = ToGpu::NewArea {
                area: Area::Read,
                len: file.len(),
            };
            let sent = link.send_msg(&message, &[file.fd()]);
            link.read = Some(file);
            self.sent(sent)?;
        }
        let request = match request {
            ReadRequest::Pixels {
                x,
                y,
                width,
                height,
                format,
                kind,
                pack,
                ..
            } => ReadRequest::Pixels {
                x,
                y,
                width,
                height,
                format,
                kind,
                pack,
                offset: 0,
            },
            ReadRequest::DrawingBuffer { .. } => ReadRequest::DrawingBuffer { offset: 0 },
            ReadRequest::Buffer {
                buffer,
                source_offset,
                len,
                ..
            } => ReadRequest::Buffer {
                buffer,
                source_offset,
                len,
                offset: 0,
            },
        };
        let sequence = self.request(Reply::ReadDone(context, 0), |sequence| ToGpu::Read {
            context,
            sequence,
            request,
        })?;
        self.wait_for(|l| l.reads.contains_key(&(context, sequence)))?;
        let link = self.link.as_mut().ok_or(HostError::ProcessEnded)?;
        if link.reads.remove(&(context, sequence)) != Some(true) {
            return Err(HostError::NoContext(context));
        }
        let mut out = vec![0u8; len as usize];
        link.read
            .as_ref()
            .ok_or(HostError::ProcessEnded)?
            .read_at(0, &mut out)?;
        Ok(out)
    }

    /// Sends a message that asks for `reply` (whose sequence number is
    /// filled in) and records its deadline.
    fn request(
        &mut self,
        reply: Reply,
        message: impl FnOnce(u64) -> ToGpu,
    ) -> Result<u64, HostError> {
        self.read_ready()?;
        let link = self.link.as_mut().ok_or(HostError::ProcessEnded)?;
        let sequence = link.next_sequence;
        link.next_sequence += 1;
        let reply = match reply {
            Reply::Presented(context, _) => Reply::Presented(context, sequence),
            Reply::ReadDone(context, _) => Reply::ReadDone(context, sequence),
            other => other,
        };
        link.add_pending(reply);
        let sent = link.send_msg(&message(sequence), &[]);
        self.sent(sent)?;
        Ok(sequence)
    }

    /// Sends the test-only command that makes the GPU process abort.
    #[cfg(feature = "gpu-test-commands")]
    pub fn test_crash(&mut self) -> Result<(), HostError> {
        let link = self.link()?;
        let sent = link.send_msg(&ToGpu::TestCrash, &[]);
        self.sent(sent)
    }

    /// When the earliest outstanding reply is due (its deadline), if any.
    /// A page's event loop wakes then (M23 step 5a4b), so that
    /// [`Channel::poll`] finds a passed deadline also while the page has no
    /// other work.
    pub fn next_due(&self) -> Option<Instant> {
        self.link.as_ref()?.pending.iter().map(|p| p.due).min()
    }

    /// Handles the messages that are there and checks the deadlines,
    /// without waiting; gives the events since the last call.
    pub fn poll(&mut self) -> Vec<Event> {
        let started = Instant::now();
        while let Some(link) = self.link.as_ref() {
            match try_receive(&link.socket) {
                Receive::Message(message) => {
                    if self.handle(message).is_err() || started.elapsed() > MESSAGE_TIMEOUT {
                        break;
                    }
                }
                Receive::Timeout => {
                    #[cfg(target_os = "macos")]
                    if self.process_gone(link) {
                        self.end(End::Crashed);
                        break;
                    }
                    let now = Instant::now();
                    if link.pending.iter().any(|p| p.due <= now) {
                        self.end(End::Deadline);
                    }
                    break;
                }
                Receive::Closed => {
                    self.end(End::Crashed);
                }
                Receive::Bad(error) => {
                    log::warn!("a malformed message from the GPU process: {error}");
                    self.end(End::Crashed);
                }
            }
        }
        self.events.take()
    }

    /// Handles the messages that are already in the socket, without waiting
    /// and without checking deadlines (before a send, so that the replies
    /// of a page that does not wait never pile up in the socket).
    fn read_ready(&mut self) -> Result<(), HostError> {
        let started = Instant::now();
        while let Some(link) = self.link.as_ref() {
            match try_receive(&link.socket) {
                Receive::Message(message) => {
                    self.handle(message)?;
                    if started.elapsed() > MESSAGE_TIMEOUT {
                        break;
                    }
                }
                Receive::Timeout => return Ok(()),
                Receive::Closed => return Err(self.end(End::Crashed)),
                Receive::Bad(error) => {
                    log::warn!("a malformed message from the GPU process: {error}");
                    return Err(self.end(End::Crashed));
                }
            }
        }
        Ok(())
    }

    /// The events since the last call, without handling messages.
    pub fn take_events(&mut self) -> Vec<Event> {
        self.events.take()
    }

    /// The result of a send: a failure means that the process ended.
    fn sent(&mut self, result: Result<(), Error>) -> Result<(), HostError> {
        match result {
            Ok(()) => Ok(()),
            Err(error) => {
                log::debug!("a send to the GPU process failed: {error}");
                let end = match end_cause(&error) {
                    EndCause::Deadline => End::Deadline,
                    EndCause::Crashed => End::Crashed,
                };
                Err(self.end(end))
            }
        }
    }

    /// Handles messages until `done`, the earliest deadline of a pending
    /// reply, or the process's end.
    fn wait_for(&mut self, done: impl Fn(&Link) -> bool) -> Result<(), HostError> {
        let started = Instant::now();
        loop {
            let link = self.link.as_ref().ok_or(HostError::ProcessEnded)?;
            if done(link) {
                return Ok(());
            }
            let Some(due) = link.pending.iter().map(|p| p.due).min() else {
                // Nothing that could make `done` true is on its way.
                return Err(HostError::ProcessEnded);
            };
            #[cfg(not(target_os = "macos"))]
            let received = receive_until(&link.socket, due);
            #[cfg(target_os = "macos")]
            let received = self.receive_until(link, due);
            match received {
                Receive::Message(message) => {
                    self.handle(message)?;
                    // Messages that came before the deadline are taken after it, but a process
                    // that keeps sending others than the reply is late.
                    let late = due.max(started) + MESSAGE_TIMEOUT;
                    if Instant::now() > late && !self.link.as_ref().is_some_and(&done) {
                        return Err(self.end(End::Deadline));
                    }
                }
                Receive::Timeout => return Err(self.end(End::Deadline)),
                Receive::Closed => return Err(self.end(End::Crashed)),
                Receive::Bad(error) => {
                    log::warn!("a malformed message from the GPU process: {error}");
                    return Err(self.end(End::Crashed));
                }
            }
        }
    }

    /// Applies one message of the GPU process; an unexpected reply is
    /// malformed and ends the process.
    fn handle(&mut self, message: ToBrowser) -> Result<(), HostError> {
        let link = self.link.as_mut().ok_or(HostError::ProcessEnded)?;
        let expected = match message {
            ToBrowser::Consumed { buffer, sequence } => {
                let ok = link.answer(Reply::Consumed(buffer, sequence));
                if ok {
                    link.in_use[usize::from(buffer)] = None;
                }
                ok
            }
            ToBrowser::Completed { sequence } => {
                let ok = link.answer(Reply::Completed(sequence));
                if ok {
                    self.events.push(Event::Completed { sequence });
                }
                ok
            }
            ToBrowser::Presented { context, sequence } => {
                let ok = link.answer(Reply::Presented(context, sequence));
                if ok {
                    link.presented.insert(context, sequence);
                }
                ok
            }
            ToBrowser::ReadDone {
                context,
                sequence,
                ok: read,
            } => {
                let ok = link.answer(Reply::ReadDone(context, sequence));
                if ok {
                    link.reads.insert((context, sequence), read);
                }
                ok
            }
            ToBrowser::ContextCreated { context, result } => {
                let ok = link.answer(Reply::Created(context));
                if ok {
                    link.created.insert(context, result);
                }
                ok
            }
            ToBrowser::Errors { context, codes } => {
                let bytes = size_of_val(codes.as_slice());
                !link.contexts.contains_key(&context)
                    || self
                        .events
                        .push_unasked(Event::Errors { context, codes }, bytes)
            }
            ToBrowser::ProgramFailed {
                context,
                program,
                shader_log,
                link_log,
            } => {
                let bytes = shader_log.len() + link_log.len();
                let event = Event::ProgramFailed {
                    context,
                    program,
                    shader_log,
                    link_log,
                };
                !link.contexts.contains_key(&context) || self.events.push_unasked(event, bytes)
            }
            ToBrowser::ContextLost { context, reason } => {
                {
                    let mut info = lock_page(&link.info);
                    if context.is_none() {
                        info.reset = true;
                    }
                    if reason == LossReason::Guilty && context.is_some() {
                        info.guilty = true;
                    }
                }
                for (&id, c) in &mut link.contexts {
                    if !c.lost && context.is_none_or(|lost| lost == id) {
                        c.lost = true;
                        self.events.push(Event::ContextLost {
                            context: id,
                            loss: Loss::Gpu(reason),
                        });
                    }
                }
                true
            }
            ToBrowser::QueryResults { context, results } => {
                let bytes = size_of_val(results.as_slice());
                !link.contexts.contains_key(&context)
                    || self
                        .events
                        .push_unasked(Event::QueryResults { context, results }, bytes)
            }
            ToBrowser::Hello { .. } | ToBrowser::Ready(_) => false,
        };
        if expected {
            Ok(())
        } else {
            log::warn!("an unexpected message from the GPU process");
            Err(self.end(End::Crashed))
        }
    }

    /// Ends the link after the process's end, a passed deadline, a send
    /// that timed out or a malformed message: reports it to the host (which
    /// kills and reaps the process and assigns the blame) and loses every
    /// context.
    fn end(&mut self, end: End) -> HostError {
        let Some(link) = self.link.take() else {
            return HostError::ProcessEnded;
        };
        let cause = match end {
            End::Deadline => EndCause::Deadline,
            End::Crashed => EndCause::Crashed,
        };
        self.host.process_ended(link.generation, cause);
        let mut lost: Vec<u32> = link
            .contexts
            .iter()
            .filter(|(_, c)| !c.lost)
            .map(|(&id, _)| id)
            .collect();
        lost.sort_unstable();
        for context in lost {
            self.events.push(Event::ContextLost {
                context,
                loss: Loss::ProcessEnded,
            });
        }
        HostError::ProcessEnded
    }
}

/// A side of a drawing buffer: 1 to [`MAX_TEXTURE_SIZE`] (the GPU
/// process ends a channel that sends another).
fn check_size(width: u32, height: u32) -> Result<(), HostError> {
    for side in [width, height] {
        if side == 0 || side > MAX_TEXTURE_SIZE {
            return Err(HostError::Protocol(Error::OutOfRange {
                what: "drawing buffer size",
                value: u64::from(side),
            }));
        }
    }
    Ok(())
}

impl Link {
    /// The link of a new connection: the command buffers are made (they go
    /// to the GPU process with [`Link::announce_buffers`]).
    fn open(connection: Connection, deadline: Duration) -> Result<Link, HostError> {
        let buffers = [
            SharedFile::create("swb-webgl-commands", COMMAND_BUFFER_SIZE)?,
            SharedFile::create("swb-webgl-commands", COMMAND_BUFFER_SIZE)?,
        ];
        Ok(Link {
            generation: connection.generation,
            info: connection.info,
            deadline,
            socket: connection.socket,
            #[cfg(target_os = "macos")]
            peer_end: Some(connection.peer_end),
            ready: connection.ready,
            buffers,
            in_use: [None, None],
            next_buffer: 0,
            encoder: Encoder::new(COMMAND_BUFFER_SIZE as usize),
            early_at: EARLY_FLUSH.unwrap_or(usize::MAX),
            current: None,
            next_sequence: 1,
            last_flush: 0,
            transfer: None,
            transfer_used: 0,
            read: None,
            contexts: HashMap::new(),
            pending: Vec::new(),
            created: HashMap::new(),
            presented: HashMap::new(),
            reads: HashMap::new(),
            _slot: connection.slot,
        })
    }

    /// Sends the command buffers to the GPU process.
    fn announce_buffers(&self) -> Result<(), Error> {
        for (index, file) in self.buffers.iter().enumerate() {
            let message = ToGpu::NewArea {
                area: Area::CommandBuffer(index as u8),
                len: COMMAND_BUFFER_SIZE,
            };
            self.send_msg(&message, &[file.fd()])?;
        }
        Ok(())
    }

    /// Sends a message with a send timeout of the time left to the
    /// earliest due reply (or the deadline, if none is due): a GPU process
    /// that does not read ends the process at the deadline, not never.
    fn send_msg<M: Message>(&self, message: &M, files: &[BorrowedFd<'_>]) -> Result<(), Error> {
        let left = self
            .pending
            .iter()
            .map(|p| p.due)
            .min()
            .map_or(self.deadline, |due| {
                due.saturating_duration_since(Instant::now())
            })
            .min(self.deadline);
        send_within(&self.socket, message, files, left)
    }

    /// Publishes the oldest outstanding requests to the host's blame state.
    fn publish(&self) {
        let mut info = lock_page(&self.info);
        info.oldest_due = self.pending.iter().map(|p| p.due).min();
        info.oldest_completed_due = self
            .pending
            .iter()
            .filter(|p| matches!(p.reply, Reply::Completed(_)))
            .map(|p| p.due)
            .min();
    }

    /// Records that `reply` is due within the deadline from now (before the
    /// request is sent, so that a send that blocks counts as outstanding).
    fn add_pending(&mut self, reply: Reply) {
        self.pending.push(Pending {
            reply,
            due: Instant::now() + self.deadline,
        });
        self.publish();
    }

    /// Appends the records of `command` for `context` (with `UseContext`
    /// first after a switch); the encoder is unchanged on an error.
    fn push(&mut self, context: u32, command: &Command<'_>) -> Result<(), Error> {
        if self.current == Some(context) {
            return self.encoder.push(command);
        }
        let before = self.encoder.bytes().len();
        self.encoder.push(&Command::UseContext { context })?;
        if let Err(error) = self.encoder.push(command) {
            self.encoder.truncate(before);
            return Err(error);
        }
        self.current = Some(context);
        Ok(())
    }

    /// True if `reply` is pending.
    fn awaits(&self, reply: Reply) -> bool {
        self.pending.iter().any(|p| p.reply == reply)
    }

    /// Removes a pending reply; false if it was not pending.
    fn answer(&mut self, reply: Reply) -> bool {
        match self.pending.iter().position(|p| p.reply == reply) {
            Some(index) => {
                #[cfg(target_os = "macos")]
                self.peer_has_its_end();
                self.pending.remove(index);
                self.publish();
                true
            }
            None => false,
        }
    }
}

impl Drop for Channel {
    /// Takes the replies that already came, so that the host's blame state
    /// does not keep a request that was answered: a dropped channel's
    /// outstanding requests stay there until the process ends.
    fn drop(&mut self) {
        if self.link.as_ref().is_some_and(|l| !l.pending.is_empty()) {
            let _ = self.read_ready();
        }
    }
}
