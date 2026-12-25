//! The GL thread of the GPU process (ADR 0060 sections 1 to 5): the
//! handshake, the display, and the loop that runs the messages of all
//! channels in the order of their arrival.
//!
//! A flush: the GPU process copies the flushed bytes out of the command
//! buffer once, decodes and runs the records one at a time (each checked
//! against the ids as they are after the previous one), sends `Errors`,
//! `ProgramFailed` and `ContextLost` of the flush, then `Consumed` (the
//! buffer and the flush's transfer data are free again), and makes a fence
//! in each context that the flush used. When all fences of a flush have
//! signaled it asks the driver for each context's reset status and sends
//! `Completed`. Between messages the loop waits at most 1 ms on the oldest
//! fence, so that an endless shader never stops it from reading messages
//! (its own calls of that context then block, and the browser's deadline
//! ends the process).
//!
//! A reset (`glGetGraphicsResetStatus` other than `NO_ERROR`) can affect
//! every context of the device (`KHR_robustness`), so the process reports
//! every context lost (`GUILTY_CONTEXT_RESET` names its context first) and
//! exits; a new process gets a new display.

use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use swb_gl_ffi::{
    Access, BytesMut, Display, Fence, GL_ALREADY_SIGNALED, GL_CONDITION_SATISFIED,
    GL_GUILTY_CONTEXT_RESET, GL_INNOCENT_CONTEXT_RESET, GL_NO_ERROR, GL_TIMEOUT_EXPIRED, GlContext,
    SharedMemory, transfer_size,
};
use swb_gpu_ipc::{
    Area, BUILD_ID, Command, ContextAttributes, Decoder, ErrorCode, FormatSamples, LIMITS, Limit,
    LimitKind, LimitValues, LossReason, MAX_QUERY_RESULTS, MAX_TEXT, PRECISION_TYPES,
    PROTOCOL_VERSION, Precision, QueryResult, ReadRequest, Ready, RenderbufferFormat, ShaderKind,
    ToBrowser, ToGpu, UniformName, decode_uniform_names, frame_image_size, receive, send,
};

#[cfg(target_os = "macos")]
use crate::Restarts;
use crate::drawing::DrawingBuffer;
use crate::execute::{DriverLimits, Env, Live, Lost, QueryAnswer, ZERO_PART, copy, layout};
use crate::ids::{ChannelIds, ContextIds};
use crate::io::{self, Input};

/// The most contexts of one GPU process (the browser allows 32, ADR 0060
/// section 6).
const MAX_CONTEXTS: usize = 64;
/// The most channels of one GPU process; a further `Open` ends the new
/// channel only (each channel has a reader thread).
const MAX_CHANNELS: usize = 64;
/// How long an answer may wait for room in a channel's socket. The GL
/// thread never blocks on one page: a page that does not read its answers
/// ends its channel.
const SEND_TIMEOUT: Duration = Duration::from_millis(5);
/// How long the loop waits on a fence when no message is there.
const FENCE_WAIT: Duration = Duration::from_millis(1);

/// A context of a channel: its ids (always) and the driver's context
/// (while it is not lost).
struct Context {
    ids: ContextIds,
    live: Option<Live>,
}

/// A channel: its socket for the answers, its areas and contexts.
struct Channel {
    /// The `Open` that made it (see [`Input::Open`]).
    generation: u64,
    socket: UnixStream,
    /// An answer did not go out (the browser does not read, or closed the
    /// socket): the loop ends the channel.
    broken: Cell<bool>,
    buffers: [Option<SharedMemory>; 2],
    transfer: Option<SharedMemory>,
    read: Option<SharedMemory>,
    contexts: HashMap<u32, Context>,
    /// When the last completed flush completed.
    completed: Option<Instant>,
}

impl Channel {
    /// Sends an answer. A failure (the socket has no room within
    /// [`SEND_TIMEOUT`], or the browser closed it) breaks the channel: the
    /// socket shuts down at once (no half message follows) and the loop
    /// ends the channel.
    fn send(&self, message: &ToBrowser) {
        if self.broken.get() {
            return;
        }
        if let Err(error) = send(&self.socket, message, &[]) {
            // The page's end is gone (it closed normally): no warning.
            if is_peer_gone(&error) {
                log::debug!("an answer was not sent, the channel ends: {error}");
            } else {
                log::warn!("an answer was not sent, the channel ends: {error}");
            }
            self.broken.set(true);
            let _ = self.socket.shutdown(Shutdown::Both);
        }
    }
}

/// An error of a send that means the socket's peer is gone (the page
/// closed its channel), not a page that is slow or broken.
fn is_peer_gone(error: &swb_gpu_ipc::Error) -> bool {
    match error {
        swb_gpu_ipc::Error::Closed => true,
        swb_gpu_ipc::Error::Io(e) => matches!(
            e.kind(),
            std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset
        ),
        _ => false,
    }
}

/// A flush that has not completed.
struct PendingFlush {
    channel: u32,
    sequence: u64,
    /// When its records had run and its fences were made.
    submitted: Instant,
    /// The contexts of the flush, for the reset check.
    contexts: Vec<u32>,
    /// The fences that have not signaled, by context.
    fences: Vec<(u32, Fence)>,
    /// The queries that ended in the flush whose result is not read yet:
    /// (context, query, serial), one entry for each query (the last end),
    /// in the order of those ends.
    queries: Vec<(u32, u32, u32)>,
    /// The results read so far, in the order of `queries`: each query is
    /// read once, however long another one takes.
    read: Vec<(u32, QueryResult)>,
}

/// The last end of each query of a flush, in the order of those ends.
fn last_query_ends(ends: Vec<(u32, u32, u32)>) -> Vec<(u32, u32, u32)> {
    let mut out: Vec<(u32, u32, u32)> = Vec::with_capacity(ends.len());
    let mut position: HashMap<(u32, u32), usize> = HashMap::new();
    for end in ends {
        if let Some(&at) = position.get(&(end.0, end.1)) {
            out[at].2 = end.2;
        } else {
            position.insert((end.0, end.1), out.len());
            out.push(end);
        }
    }
    out
}

/// The state of the GL thread.
struct Server {
    display: Rc<Display>,
    limits: DriverLimits,
    /// `--gpu-test-commands` (read only with the Cargo feature).
    #[cfg_attr(
        not(feature = "gpu-test-commands"),
        expect(dead_code, reason = "read by the test commands only")
    )]
    test_commands: bool,
    channels: HashMap<u32, Channel>,
    pending: VecDeque<PendingFlush>,
    zeros: Vec<u8>,
    /// The resets of the device so far, to judge the next one.
    restarts: Restarts,
}

/// A message that ends its channel.
type Bad = String;

/// The handshake, the display, `Ready`, then the loop; gives the exit
/// status when the process does not end by `exit` first.
pub(crate) fn serve(control: UnixStream, test_commands: bool) -> i32 {
    match receive::<ToGpu>(&control) {
        Ok(received) => match received.message {
            ToGpu::Hello { version, build_id } => {
                if version != PROTOCOL_VERSION || build_id != BUILD_ID {
                    log::warn!(
                        "the browser is a different build (protocol {version}, build {build_id:#x})"
                    );
                }
            }
            other => {
                log::error!("the first message is {other:?}, not Hello");
                return 1;
            }
        },
        Err(swb_gpu_ipc::Error::Closed) => return 0,
        Err(error) => {
            log::error!("the handshake: {error}");
            return 1;
        }
    }
    let hello = ToBrowser::Hello {
        version: PROTOCOL_VERSION,
        build_id: BUILD_ID,
    };
    if send(&control, &hello, &[]).is_err() {
        return 1;
    }
    let (display, ready, limits) = match open_display() {
        Ok(opened) => opened,
        Err(error) => {
            log::error!("no WebGL: {error}");
            return 3;
        }
    };
    // After the display and the probe context: the driver's own start-up
    // memory is not counted in the limit.
    crate::limit_memory();
    if send(&control, &ToBrowser::Ready(Box::new(ready)), &[]).is_err() {
        return 1;
    }
    let (queue, inputs) = std::sync::mpsc::sync_channel(io::QUEUE);
    io::spawn_control_reader(control, queue);
    let server = Server {
        display,
        limits,
        test_commands,
        channels: HashMap::new(),
        pending: VecDeque::new(),
        zeros: vec![0; ZERO_PART],
        restarts: Restarts::default(),
    };
    server.run(&inputs)
}

/// The display, what the driver reports, and the limits that the process
/// checks itself.
fn open_display() -> Result<(Rc<Display>, Ready, DriverLimits), String> {
    let display = Display::open().map_err(|e| e.to_string())?;
    let mut probe = GlContext::new(&display).map_err(|e| e.to_string())?;
    let info = probe.info().map_err(|e| e.to_string())?;
    let (extensions, max_anisotropy) =
        crate::extensions::detect(&mut probe, &info.extensions).map_err(|e| e.to_string())?;
    let mut limits = Vec::new();
    for query in LIMITS {
        let values = match query.kind {
            LimitKind::Integer => {
                let v = probe
                    .integer_limit(query.pname)
                    .map_err(|e| e.to_string())?;
                LimitValues::Integer([
                    v.first().copied().unwrap_or(0),
                    v.get(1).copied().unwrap_or(0),
                ])
            }
            LimitKind::Float => {
                let v = probe.float_limit(query.pname).map_err(|e| e.to_string())?;
                LimitValues::Float([
                    f64::from(v.first().copied().unwrap_or(0.0)),
                    f64::from(v.get(1).copied().unwrap_or(0.0)),
                ])
            }
        };
        limits.push(Limit {
            pname: query.pname,
            values,
        });
    }
    let mut precisions = Vec::new();
    for shader in [ShaderKind::Vertex, ShaderKind::Fragment] {
        for precision in PRECISION_TYPES {
            let [low, high, bits] = probe
                .shader_precision(shader.gl(), precision)
                .map_err(|e| e.to_string())?;
            precisions.push(Precision {
                shader,
                precision,
                range: [low, high],
                bits,
            });
        }
    }
    let mut samples = Vec::new();
    for &format in RenderbufferFormat::ALL {
        let needed = format.extensions();
        if !needed.is_empty() && !needed.iter().any(|e| extensions.has(*e)) {
            continue;
        }
        let counts = probe
            .internalformat_samples(format.gl())
            .map_err(|e| e.to_string())?;
        samples.push(FormatSamples { format, counts });
    }
    let text = |s: &str| cut_text(s).to_owned();
    let ready = Ready {
        vendor: text(&info.vendor),
        renderer: text(&info.renderer),
        version: text(&info.version),
        glsl: text(&info.glsl),
        robust_access: info.robust_access,
        limits,
        precisions,
        samples,
        extensions,
        max_anisotropy,
    };
    let mut driver = driver_limits(&ready.limits);
    driver.extensions = extensions;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "detect gives 0 or a value from 1 to 64"
    )]
    {
        driver.max_anisotropy = max_anisotropy as u32;
    }
    log::debug!(
        "display {:?}: {} {} ({})",
        display.info().kind,
        ready.vendor,
        ready.renderer,
        ready.version
    );
    Ok((display, ready, driver))
}

/// The longest prefix of `text` that a message carries ([`MAX_TEXT`]
/// bytes, on a character boundary).
fn cut_text(text: &str) -> &str {
    let mut end = text.len().min(MAX_TEXT);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The limits that the process checks, from `Ready`'s values.
fn driver_limits(limits: &[Limit]) -> DriverLimits {
    let get = |name: &str| -> Option<[i64; 2]> {
        let query = LIMITS.iter().find(|q| q.name == name)?;
        match limits.iter().find(|l| l.pname == query.pname)?.values {
            LimitValues::Integer(values) => Some(values),
            LimitValues::Float(_) => None,
        }
    };
    let side = |name: &str, default: u32| {
        get(name).map_or(default, |v| v[0].clamp(0, i64::from(u32::MAX)) as u32)
    };
    let defaults = DriverLimits::default();
    DriverLimits {
        texture_size: side("MAX_TEXTURE_SIZE", defaults.texture_size),
        cube_map_size: side("MAX_CUBE_MAP_TEXTURE_SIZE", defaults.cube_map_size),
        texture_3d_size: side("MAX_3D_TEXTURE_SIZE", defaults.texture_3d_size),
        array_layers: side("MAX_ARRAY_TEXTURE_LAYERS", defaults.array_layers),
        renderbuffer_size: side("MAX_RENDERBUFFER_SIZE", defaults.renderbuffer_size),
        viewport: get("MAX_VIEWPORT_DIMS").map_or(defaults.viewport, |v| {
            v.map(|side| side.clamp(0, i64::from(u32::MAX)) as u32)
        }),
        samples: get("MAX_SAMPLES").map_or(defaults.samples, |v| v[0]),
        texture_units: side("MAX_COMBINED_TEXTURE_IMAGE_UNITS", defaults.texture_units),
        draw_buffers: side("MAX_DRAW_BUFFERS", defaults.draw_buffers),
        color_attachments: side("MAX_COLOR_ATTACHMENTS", defaults.color_attachments),
        // `open_display` sets them from the probes.
        extensions: defaults.extensions,
        max_anisotropy: defaults.max_anisotropy,
    }
}

impl Server {
    fn run(mut self, inputs: &Receiver<Input>) -> i32 {
        loop {
            let input = if self.pending.is_empty() {
                match inputs.recv() {
                    Ok(input) => Some(input),
                    Err(_) => return 1,
                }
            } else {
                match inputs.try_recv() {
                    Ok(input) => Some(input),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => return 1,
                }
            };
            let wait = input.is_none();
            if let Some(input) = input {
                self.handle(input);
            }
            self.complete_flushes(wait);
            self.close_broken();
        }
    }

    /// Ends the channels whose answers did not go out.
    fn close_broken(&mut self) {
        let broken: Vec<u32> = self
            .channels
            .iter()
            .filter(|(_, c)| c.broken.get())
            .map(|(&id, _)| id)
            .collect();
        for channel in broken {
            self.close(channel);
        }
    }

    /// True if `generation` is the `Open` of the channel that is open under
    /// the id `channel`; the inputs of any other reader (a duplicate `Open`,
    /// a channel that ended) are dropped.
    fn current(&self, channel: u32, generation: u64) -> bool {
        self.channels
            .get(&channel)
            .is_some_and(|c| c.generation == generation)
    }

    fn handle(&mut self, input: Input) {
        match input {
            Input::Open {
                channel,
                generation,
                socket,
            } => {
                if self.channels.contains_key(&channel) {
                    log::warn!("channel {channel} opened twice");
                    let _ = socket.shutdown(Shutdown::Both);
                    return;
                }
                if self.channels.len() >= MAX_CHANNELS {
                    log::warn!("channel {channel}: the GPU process has {MAX_CHANNELS} channels");
                    let _ = socket.shutdown(Shutdown::Both);
                    return;
                }
                if let Err(error) = socket.set_write_timeout(Some(SEND_TIMEOUT)) {
                    log::warn!("channel {channel}: {error}");
                    let _ = socket.shutdown(Shutdown::Both);
                    return;
                }
                self.channels.insert(
                    channel,
                    Channel {
                        generation,
                        broken: Cell::new(false),
                        socket,
                        buffers: [None, None],
                        transfer: None,
                        read: None,
                        contexts: HashMap::new(),
                        completed: None,
                    },
                );
            }
            Input::Closed {
                channel,
                generation,
            } => {
                if self.current(channel, generation) {
                    self.close(channel);
                }
            }
            Input::Bad {
                channel,
                generation,
                error,
            } => {
                if self.current(channel, generation) {
                    log::warn!("channel {channel}: a malformed message: {error}");
                    self.close(channel);
                }
            }
            Input::Message {
                channel,
                generation,
                message,
                files,
            } => {
                if !self.current(channel, generation) {
                    return;
                }
                if let Err(error) = self.message(channel, &message, files) {
                    log::warn!("channel {channel}: {error}");
                    self.close(channel);
                }
            }
        }
    }

    /// Ends a channel: its contexts go (the driver's with them).
    fn close(&mut self, channel: u32) {
        self.pending.retain(|p| p.channel != channel);
        if let Some(state) = self.channels.remove(&channel) {
            let _ = state.socket.shutdown(Shutdown::Both);
        }
    }

    fn channel(&mut self, channel: u32) -> Result<&mut Channel, Bad> {
        self.channels
            .get_mut(&channel)
            .ok_or_else(|| "a message of a channel that is not open".to_owned())
    }

    fn message(&mut self, channel: u32, message: &ToGpu, files: Vec<OwnedFd>) -> Result<(), Bad> {
        let mut files = files.into_iter();
        match *message {
            ToGpu::Hello { .. } | ToGpu::Open { .. } => {
                Err("a message of the control socket on a channel".to_owned())
            }
            ToGpu::NewArea { area, len } => {
                let file = files.next().ok_or("an area without its file")?;
                let access = if area == Area::Read {
                    Access::ReadWrite
                } else {
                    Access::ReadOnly
                };
                let memory = SharedMemory::map(file, len, access).map_err(|e| e.to_string())?;
                let state = self.channel(channel)?;
                match area {
                    Area::CommandBuffer(index) => {
                        let slot = state
                            .buffers
                            .get_mut(usize::from(index))
                            .ok_or("a command buffer index")?;
                        *slot = Some(memory);
                    }
                    Area::Transfer => state.transfer = Some(memory),
                    Area::Read => state.read = Some(memory),
                }
                Ok(())
            }
            ToGpu::CreateContext {
                context,
                attributes,
                width,
                height,
            } => {
                let file = files.next().ok_or("a context without its frame image")?;
                self.create_context(channel, context, attributes, [width, height], file)
            }
            ToGpu::Resize {
                context,
                width,
                height,
            } => {
                let file = files.next().ok_or("a resize without its frame image")?;
                self.resize(channel, context, [width, height], file)
            }
            ToGpu::DestroyContext { context } => {
                let state = self.channel(channel)?;
                state
                    .contexts
                    .remove(&context)
                    .ok_or("the end of a context that does not exist")?;
                for flush in &mut self.pending {
                    if flush.channel == channel {
                        flush.fences.retain(|(c, _)| *c != context);
                        flush.contexts.retain(|c| *c != context);
                    }
                }
                Ok(())
            }
            ToGpu::Flush {
                buffer,
                len,
                sequence,
            } => self.flush(channel, buffer, len, sequence),
            ToGpu::Present { context, sequence } => self.present(channel, context, sequence),
            ToGpu::Read {
                context,
                sequence,
                request,
            } => self.read(channel, context, sequence, request),
            #[cfg(feature = "gpu-test-commands")]
            ToGpu::TestCrash => {
                if !self.test_commands {
                    return Err("a test command without --gpu-test-commands".to_owned());
                }
                log::warn!("the test command TestCrash: aborting");
                // No core file of a crash on purpose.
                #[cfg(not(target_os = "macos"))]
                let _ = rustix::process::set_dumpable_behavior(
                    rustix::process::DumpableBehavior::NotDumpable,
                );
                // macOS: no crash report of a crash on purpose.
                #[cfg(target_os = "macos")]
                crate::mac::end_process();
                std::process::abort();
            }
        }
    }

    fn create_context(
        &mut self,
        channel: u32,
        context: u32,
        attributes: ContextAttributes,
        [width, height]: [u32; 2],
        file: OwnedFd,
    ) -> Result<(), Bad> {
        let total: usize = self.channels.values().map(|c| c.contexts.len()).sum();
        let display = Rc::clone(&self.display);
        let limits = self.limits;
        let state = self.channel(channel)?;
        // 0 means "every context" in `ContextLost`.
        if context == 0 || state.contexts.contains_key(&context) {
            return Err(format!("context {context} cannot be a new context"));
        }
        let result = if total >= MAX_CONTEXTS {
            Err(format!("the GPU process has {MAX_CONTEXTS} contexts"))
        } else {
            new_context(&display, &limits, attributes, [width, height], file)
        };
        let reply = match result {
            Ok(live) => {
                state.contexts.insert(
                    context,
                    Context {
                        ids: ContextIds::default(),
                        live: Some(live),
                    },
                );
                Ok(())
            }
            Err(reason) => {
                log::warn!("context {context}: {reason}{}", crate::limit_note());
                Err(cut_text(&reason).to_owned())
            }
        };
        state.send(&ToBrowser::ContextCreated {
            context,
            result: reply,
        });
        Ok(())
    }

    fn resize(
        &mut self,
        channel: u32,
        context: u32,
        [width, height]: [u32; 2],
        file: OwnedFd,
    ) -> Result<(), Bad> {
        let limits = self.limits;
        let state = self.channel(channel)?;
        let entry = state
            .contexts
            .get_mut(&context)
            .ok_or("a resize of a context that does not exist")?;
        let Some(live) = entry.live.as_mut() else {
            return Ok(());
        };
        let frame = check_size(&limits, width, height).and_then(|()| {
            SharedMemory::map(file, frame_image_size(width, height), Access::ReadWrite)
                .map_err(|e| e.to_string())
        });
        let result = match frame {
            Ok(frame) => live.resize(width, height, frame),
            Err(reason) => {
                log::warn!(
                    "context {context}: the resize failed: {reason}{}",
                    crate::limit_note()
                );
                Err(Lost::Reason(LossReason::OutOfMemory))
            }
        };
        if let Err(lost) = result {
            lost_context(state, context, lost);
        }
        Ok(())
    }

    fn flush(&mut self, channel: u32, buffer: u8, len: u32, sequence: u64) -> Result<(), Bad> {
        let limits = self.limits;
        let Server {
            channels, zeros, ..
        } = self;
        let state = channels
            .get_mut(&channel)
            .ok_or("a flush of a channel that is not open")?;
        let memory = state
            .buffers
            .get(usize::from(buffer))
            .and_then(Option::as_ref)
            .ok_or("a flush of a command buffer that was not given")?;
        let mut bytes = vec![0u8; len as usize];
        memory.read(0, &mut bytes).map_err(|e| e.to_string())?;
        let transfer_len = state.transfer.as_ref().map_or(0, |t| t.len() as u64);
        let mut run = FlushRun::default();
        let mut decoder = Decoder::new(&bytes, transfer_len);
        let mut current: Option<u32> = None;
        loop {
            let view = ChannelIds {
                contexts: &state.contexts,
                current: current.and_then(|c| state.contexts.get(&c)).map(|c| &c.ids),
            };
            let Some(record) = decoder.next(&view) else {
                break;
            };
            match record {
                Ok(Command::UseContext { context }) => {
                    current = Some(context);
                    if !run.contexts.contains(&context) {
                        run.contexts.push(context);
                    }
                }
                Ok(command) => {
                    let Some(context) = current else {
                        log::warn!("channel {channel}: a record before UseContext");
                        run.lose_all = true;
                        break;
                    };
                    run_record(state, context, &command, &limits, zeros, &mut run);
                }
                Err(error) => {
                    log::warn!("channel {channel}: a record that does not decode: {error}");
                    run.lose_all = true;
                    break;
                }
            }
        }
        if run.lose_all {
            // The records after a bad one cannot be found: every context
            // of the channel may have missed some of its records.
            let all: Vec<u32> = state.contexts.keys().copied().collect();
            for context in all {
                lose(state, context, LossReason::BadCommand);
            }
        }
        for message in &run.messages {
            state.send(message);
        }
        for (context, codes) in run.errors {
            state.send(&ToBrowser::Errors { context, codes });
        }
        let mut fences = Vec::new();
        for &context in &run.contexts {
            let Some(live) = state.contexts.get(&context).and_then(|c| c.live.as_ref()) else {
                continue;
            };
            match live.gl.fence().and_then(|fence| {
                live.gl.flush()?;
                Ok(fence)
            }) {
                Ok(fence) => fences.push((context, fence)),
                Err(error) => {
                    log::warn!("context {context}: no fence: {error}");
                    lose(state, context, LossReason::Unknown);
                }
            }
        }
        state.send(&ToBrowser::Consumed { buffer, sequence });
        self.pending.push_back(PendingFlush {
            channel,
            sequence,
            submitted: Instant::now(),
            contexts: run.contexts,
            fences,
            queries: last_query_ends(run.queries),
            read: Vec::new(),
        });
        Ok(())
    }

    fn present(&mut self, channel: u32, context: u32, sequence: u64) -> Result<(), Bad> {
        let state = self.channel(channel)?;
        let entry = state
            .contexts
            .get_mut(&context)
            .ok_or("a present of a context that does not exist")?;
        if let Some(live) = entry.live.as_mut()
            && let Err(lost) = live.present()
        {
            lost_context(state, context, lost);
        }
        state.send(&ToBrowser::Presented { context, sequence });
        Ok(())
    }

    fn read(
        &mut self,
        channel: u32,
        context: u32,
        sequence: u64,
        request: ReadRequest,
    ) -> Result<(), Bad> {
        let state = self.channel(channel)?;
        let Channel { contexts, read, .. } = &mut *state;
        let area = read.as_ref().ok_or("a read without a read area")?;
        let entry = contexts
            .get_mut(&context)
            .ok_or("a read of a context that does not exist")?;
        let result = match entry.live.as_mut() {
            None => Ok(false),
            Some(live) => read_into(live, area, request),
        };
        let ok = match result {
            Ok(ok) => ok,
            Err(lost) => {
                lost_context(state, context, lost);
                false
            }
        };
        state.send(&ToBrowser::ReadDone {
            context,
            sequence,
            ok,
        });
        Ok(())
    }

    /// Sends `Completed` for the flushes whose fences all signaled, in
    /// order per channel; with `wait`, first waits at most [`FENCE_WAIT`] on
    /// the oldest fence.
    fn complete_flushes(&mut self, mut wait: bool) {
        let mut blocked: Vec<u32> = Vec::new();
        let mut index = 0;
        while index < self.pending.len() {
            let channel = self.pending[index].channel;
            if blocked.contains(&channel) {
                index += 1;
                continue;
            }
            let timeout = if wait {
                wait = false;
                FENCE_WAIT
            } else {
                Duration::ZERO
            };
            let done = self.poll_fences(index, timeout);
            let results = if done {
                self.query_results(index)
            } else {
                None
            };
            let Some(results) = results else {
                if done && !timeout.is_zero() {
                    // The fences signaled but a result is not there yet:
                    // look again after a pause, not in a busy loop.
                    std::thread::sleep(timeout);
                }
                blocked.push(channel);
                index += 1;
                continue;
            };
            let Some(flush) = self.pending.remove(index) else {
                break;
            };
            self.check_resets(&flush);
            if let Some(state) = self.channels.get_mut(&flush.channel) {
                state.completed = Some(Instant::now());
                for (context, results) in results {
                    for part in results.chunks(MAX_QUERY_RESULTS) {
                        state.send(&ToBrowser::QueryResults {
                            context,
                            results: part.to_vec(),
                        });
                    }
                }
                state.send(&ToBrowser::Completed {
                    sequence: flush.sequence,
                });
            }
        }
    }

    /// The results of the queries that ended in the pending flush `index`,
    /// by context, read after its fences signaled; `None` while the driver
    /// has not got one of them (the flush stays pending; the browser's
    /// deadline covers a driver that never answers, ADR 0060 section 5).
    /// Only the last end of a query in the flush counts. Each result is
    /// read once: the ones read stay in the flush while another is not
    /// ready.
    fn query_results(&mut self, index: usize) -> Option<Vec<(u32, Vec<QueryResult>)>> {
        let Server {
            channels, pending, ..
        } = self;
        let flush = pending.get_mut(index)?;
        let contexts = channels.get(&flush.channel).map(|c| &c.contexts);
        let mut taken = 0;
        let mut ready = true;
        for &(context, query, serial) in &flush.queries {
            let Some(live) = contexts
                .and_then(|c| c.get(&context))
                .and_then(|c| c.live.as_ref())
            else {
                taken += 1;
                continue;
            };
            match live.query_result(query, serial) {
                QueryAnswer::Skip => {}
                QueryAnswer::NotReady => {
                    ready = false;
                    break;
                }
                QueryAnswer::Value(value) => flush.read.push((
                    context,
                    QueryResult {
                        query,
                        serial,
                        value,
                    },
                )),
            }
            taken += 1;
        }
        flush.queries.drain(..taken);
        if !ready {
            return None;
        }
        let mut out: Vec<(u32, Vec<QueryResult>)> = Vec::new();
        for (context, result) in flush.read.drain(..) {
            match out.iter_mut().find(|(c, _)| *c == context) {
                Some((_, list)) => list.push(result),
                None => out.push((context, vec![result])),
            }
        }
        Some(out)
    }

    /// Polls the fences of the pending flush `index` (the first with
    /// `timeout`); true when all have signaled.
    fn poll_fences(&mut self, index: usize, timeout: Duration) -> bool {
        let Server {
            channels, pending, ..
        } = self;
        let Some(flush) = pending.get_mut(index) else {
            return true;
        };
        let contexts = channels.get(&flush.channel).map(|c| &c.contexts);
        let mut timeout = timeout.as_nanos() as u64;
        let mut remaining = Vec::new();
        for (context, fence) in flush.fences.drain(..) {
            let live = contexts
                .and_then(|c| c.get(&context))
                .and_then(|c| c.live.as_ref());
            let Some(live) = live else {
                // The context went; its fence went with it.
                continue;
            };
            let status = live.gl.client_wait(&fence, true, timeout);
            timeout = 0;
            match status {
                Ok(GL_ALREADY_SIGNALED | GL_CONDITION_SATISFIED) => {
                    let _ = live.gl.delete_fence(fence);
                }
                Ok(GL_TIMEOUT_EXPIRED) => remaining.push((context, fence)),
                other => {
                    log::warn!("context {context}: a fence wait failed: {other:?}");
                    let _ = live.gl.delete_fence(fence);
                }
            }
        }
        flush.fences = remaining;
        flush.fences.is_empty()
    }

    /// The reset check after a completed flush (ADR 0060 section 5). The
    /// work of the flush ran at most since it was submitted, or since the
    /// flush before it in the channel completed ([`Restarts`] uses the
    /// time).
    fn check_resets(&mut self, flush: &PendingFlush) {
        let Some(state) = self.channels.get(&flush.channel) else {
            return;
        };
        let began = state
            .completed
            .map_or(flush.submitted, |end| end.max(flush.submitted));
        for &context in &flush.contexts {
            let Some(live) = state.contexts.get(&context).and_then(|c| c.live.as_ref()) else {
                continue;
            };
            let Ok(Some(status)) = live.gl.reset_status() else {
                continue;
            };
            let now = Instant::now();
            let ran = now.saturating_duration_since(began);
            let status = self.restarts.judge(status, ran, now);
            if status != GL_NO_ERROR {
                self.reset(flush.channel, context, status);
            }
        }
    }

    /// Reports a reset and ends the process: every context of every
    /// channel is lost.
    fn reset(&self, channel: u32, context: u32, status: u32) -> ! {
        log::warn!("the driver reset the device ({status:#x}); every context is lost");
        let others = match status {
            GL_GUILTY_CONTEXT_RESET | GL_INNOCENT_CONTEXT_RESET => LossReason::Innocent,
            _ => LossReason::Unknown,
        };
        if status == GL_GUILTY_CONTEXT_RESET
            && let Some(state) = self.channels.get(&channel)
        {
            state.send(&ToBrowser::ContextLost {
                context: Some(context),
                reason: LossReason::Guilty,
            });
        }
        for state in self.channels.values() {
            state.send(&ToBrowser::ContextLost {
                context: None,
                reason: others,
            });
        }
        std::process::exit(3);
    }
}

/// The reset status counts as the driver gives it. (On macOS the time of
/// the work and the restarts before it decide, `mac.rs`.)
#[cfg(not(target_os = "macos"))]
#[derive(Default)]
struct Restarts {}

#[cfg(not(target_os = "macos"))]
impl Restarts {
    #[expect(clippy::unused_self, reason = "the signature of macOS")]
    fn judge(&mut self, status: u32, _ran: Duration, _now: Instant) -> u32 {
        status
    }
}

/// What a flush gathers for the browser.
#[derive(Default)]
struct FlushRun {
    /// The contexts that the flush used, in order.
    contexts: Vec<u32>,
    /// The queries that ended: (context, query, serial).
    queries: Vec<(u32, u32, u32)>,
    messages: Vec<ToBrowser>,
    errors: Vec<(u32, Vec<ErrorCode>)>,
    lose_all: bool,
}

/// Applies one record to the ids of its context and, if the context is
/// live, runs it; a record that ends the context loses it.
fn run_record(
    state: &mut Channel,
    context: u32,
    command: &Command<'_>,
    limits: &DriverLimits,
    zeros: &[u8],
    run: &mut FlushRun,
) {
    let Channel {
        contexts, transfer, ..
    } = &mut *state;
    let Some(entry) = contexts.get_mut(&context) else {
        return;
    };
    // The uniform list of a link: its element count goes to the ids.
    let mut names: Option<Vec<UniformName>> = None;
    let mut bad_list = false;
    if let Command::LinkProgram { uniforms, .. } = command {
        match copy(uniforms, transfer.as_ref())
            .ok()
            .and_then(|bytes| decode_uniform_names(&bytes).ok())
        {
            Some(list) => names = Some(list),
            None => bad_list = true,
        }
    }
    let elements = names
        .as_ref()
        .map_or(0, |list| list.iter().map(|n| n.size).sum::<u32>());
    entry.ids.apply(command, elements);
    let Some(live) = entry.live.as_mut() else {
        return;
    };
    let result = if bad_list {
        log::warn!("context {context}: a uniform list that does not decode");
        Err(Lost::Reason(LossReason::BadCommand))
    } else {
        let mut errors = Vec::new();
        let mut ended = Vec::new();
        let mut env = Env {
            transfer: transfer.as_ref(),
            limits,
            context,
            messages: &mut run.messages,
            errors: &mut errors,
            zeros,
            ended_queries: &mut ended,
        };
        let result = live.run(command, names.as_deref(), &mut env);
        run.queries.extend(
            ended
                .into_iter()
                .map(|(query, serial)| (context, query, serial)),
        );
        if !errors.is_empty() {
            match run.errors.iter_mut().find(|(c, _)| *c == context) {
                Some((_, codes)) => {
                    for code in errors {
                        if !codes.contains(&code) {
                            codes.push(code);
                        }
                    }
                }
                None => run.errors.push((context, errors)),
            }
        }
        result
    };
    if let Err(lost) = result {
        lost_context(state, context, lost);
    }
}

/// A context that a command or a present ended: a reset check, or the
/// loss of that context.
fn lost_context(state: &mut Channel, context: u32, lost: Lost) {
    match lost {
        Lost::Reason(reason) => lose(state, context, reason),
        Lost::Reset => {
            let status = state
                .contexts
                .get(&context)
                .and_then(|c| c.live.as_ref())
                .and_then(|live| live.gl.reset_status().ok().flatten());
            match status {
                Some(status) if status != GL_NO_ERROR => {
                    // Every context of the process is lost; the caller's
                    // server is not at hand here, so report this channel's
                    // and end: the other channels see the end.
                    let others = if status == GL_GUILTY_CONTEXT_RESET {
                        state.send(&ToBrowser::ContextLost {
                            context: Some(context),
                            reason: LossReason::Guilty,
                        });
                        LossReason::Innocent
                    } else {
                        LossReason::Unknown
                    };
                    state.send(&ToBrowser::ContextLost {
                        context: None,
                        reason: others,
                    });
                    log::warn!("the driver reset the device ({status:#x})");
                    std::process::exit(3);
                }
                _ => lose(state, context, LossReason::Unknown),
            }
        }
    }
}

/// Loses a context: the driver's context goes (its ids stay, so that its
/// later records still decode), and the browser hears of it.
fn lose(state: &mut Channel, context: u32, reason: LossReason) {
    let Some(entry) = state.contexts.get_mut(&context) else {
        return;
    };
    if entry.live.take().is_some() {
        log::warn!("context {context} is lost: {reason:?}");
        state.send(&ToBrowser::ContextLost {
            context: Some(context),
            reason,
        });
    }
}

/// A new context with its drawing buffer and frame image.
fn new_context(
    display: &Rc<Display>,
    limits: &DriverLimits,
    attributes: ContextAttributes,
    [width, height]: [u32; 2],
    file: OwnedFd,
) -> Result<Live, String> {
    check_size(limits, width, height)?;
    let frame = SharedMemory::map(file, frame_image_size(width, height), Access::ReadWrite)
        .map_err(|e| format!("the frame image: {e}"))?;
    let mut gl = GlContext::new(display).map_err(|e| e.to_string())?;
    let drawing = DrawingBuffer::create(&mut gl, attributes, width, height, limits.samples)
        .map_err(|e| e.0)?;
    match gl.get_error() {
        Ok(GL_NO_ERROR) => {}
        Ok(code) => return Err(format!("the driver's error {code:#x}")),
        Err(error) => return Err(error.to_string()),
    }
    Ok(Live::new(
        gl,
        drawing,
        frame,
        attributes.preserve_drawing_buffer,
    ))
}

/// A drawing buffer size within the driver's limits.
fn check_size(limits: &DriverLimits, width: u32, height: u32) -> Result<(), String> {
    let max_width = limits.renderbuffer_size.min(limits.viewport[0]);
    let max_height = limits.renderbuffer_size.min(limits.viewport[1]);
    if width == 0 || height == 0 || width > max_width || height > max_height {
        return Err(format!(
            "a drawing buffer of {width} x {height} is outside the driver's limits ({max_width} x {max_height})"
        ));
    }
    Ok(())
}

/// A read into the read area; false if the driver refused it.
fn read_into(live: &mut Live, area: &SharedMemory, request: ReadRequest) -> Result<bool, Lost> {
    match request {
        ReadRequest::Pixels {
            x,
            y,
            width,
            height,
            format,
            kind,
            pack,
            offset,
        } => {
            let pack = layout(&pack);
            let Ok(len) = transfer_size(format.gl(), kind.gl(), [width, height, 1], &pack) else {
                return Ok(false);
            };
            let Ok(range) = area.range(offset, len) else {
                return Ok(false);
            };
            live.read_pixels(
                x,
                y,
                width,
                height,
                format.gl(),
                kind.gl(),
                &pack,
                BytesMut::Shared(range),
            )
        }
        ReadRequest::DrawingBuffer { offset } => {
            let len = frame_image_size(live.drawing.width, live.drawing.height);
            let Ok(range) = area.range(offset, len) else {
                return Ok(false);
            };
            live.copy_drawing_buffer(BytesMut::Shared(range))?;
            Ok(true)
        }
        ReadRequest::Buffer {
            buffer,
            source_offset,
            len,
            offset,
        } => {
            let Ok(range) = area.range(offset, len) else {
                return Ok(false);
            };
            live.read_buffer(buffer, source_offset, BytesMut::Shared(range))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{check_size, cut_text, driver_limits};
    use crate::execute::DriverLimits;
    use swb_gpu_ipc::{LIMITS, Limit, LimitValues};

    #[test]
    fn limits_from_ready() {
        let limit = |name: &str, values: [i64; 2]| Limit {
            pname: LIMITS
                .iter()
                .find(|q| q.name == name)
                .map(|q| q.pname)
                .unwrap_or_default(),
            values: LimitValues::Integer(values),
        };
        let limits = driver_limits(&[
            limit("MAX_TEXTURE_SIZE", [16384, 0]),
            limit("MAX_VIEWPORT_DIMS", [16384, 8192]),
            limit("MAX_COLOR_ATTACHMENTS", [8, 0]),
        ]);
        assert_eq!(limits.texture_size, 16384);
        assert_eq!(limits.viewport, [16384, 8192]);
        assert_eq!(limits.color_attachments, 8);
        assert_eq!(limits.draw_buffers, DriverLimits::default().draw_buffers);
        assert!(
            check_size(&limits, 4096, 1).is_err(),
            "renderbuffer default 2048"
        );
        let limits = DriverLimits {
            renderbuffer_size: 16384,
            ..limits
        };
        assert!(check_size(&limits, 16384, 8192).is_ok());
        assert!(check_size(&limits, 16384, 8193).is_err());
        assert!(check_size(&limits, 0, 1).is_err());
        let long = "é".repeat(3000);
        assert_eq!(cut_text(&long).len(), 4096);
        assert_eq!(cut_text("short"), "short");
    }
}
