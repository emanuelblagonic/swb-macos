//! The messages on the sockets (ADR 0060 section 2): a header of 8 bytes
//! (the kind `u32` and the payload length `u32`, little endian; framing in
//! `socket.rs`) and a payload of at most 64 KiB. [`ToGpu`] goes from the
//! browser to the GPU process, [`ToBrowser`] back; their kinds do not
//! overlap, so a message in the wrong direction is an unknown kind.
//!
//! The decoders check every field: lengths, enums, the sizes of areas and
//! contexts, the limit names, and that nothing is left over. A message
//! that carries a file (a socket or a shared file) says how many
//! descriptors it has ([`Message::descriptors`]); the framing checks that
//! exactly that many came with it.

use crate::Error;
use crate::command::{MAX_TEXTURE_SIZE, PixelStore};
use crate::enums::{ErrorCode, PixelFormat, PixelType, RenderbufferFormat, ShaderKind};
use crate::limits::{
    LIMITS, Limit, LimitKind, LimitValues, PRECISION_TYPES, Precision, limit_query,
};
use crate::shared::{AREA_MAX, AREA_MIN, COMMAND_BUFFER_SIZE};
use crate::wire::{Reader, Writer};

/// The largest payload of a message.
pub const MAX_PAYLOAD: usize = 64 << 10;
/// The longest driver log of `ProgramFailed` (ADR 0060 section 6); the GPU
/// process cuts logs with [`cut_log`].
pub const MAX_LOG: usize = 30 << 10;
/// The longest renderer string or failure reason.
pub const MAX_TEXT: usize = 4096;
/// The most query results of one `QueryResults` message (12 bytes each).
pub const MAX_QUERY_RESULTS: usize = 4096;
/// The most sample counts of a format in `Ready`.
const MAX_SAMPLE_COUNTS: u32 = 16;
/// The largest `MAX_TEXTURE_MAX_ANISOTROPY_EXT` that `Ready` carries (no
/// driver reports more than 16).
const MAX_ANISOTROPY: f64 = 1024.0;

/// A message type of one direction.
pub trait Message: Sized {
    /// The kind of the header.
    fn kind(&self) -> u32;
    /// The number of descriptors that travel with the message.
    fn descriptors(&self) -> usize;
    /// The payload.
    fn encode(&self) -> Result<Vec<u8>, Error>;
    /// Reads the payload of a message of `kind`, with all checks.
    fn decode(kind: u32, payload: &[u8]) -> Result<Self, Error>;
}

/// The attributes of a context that the GPU process uses (WebGL 1 §5.2,
/// ADR 0060 section 4); `premultipliedAlpha` is the browser's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContextAttributes {
    /// `alpha`: an `RGBA8` color buffer, else `RGB8`.
    pub alpha: bool,
    /// `depth`.
    pub depth: bool,
    /// `stencil`.
    pub stencil: bool,
    /// `antialias`: 4 samples and a resolve before each present.
    pub antialias: bool,
    /// `preserveDrawingBuffer`: no clear after a present.
    pub preserve_drawing_buffer: bool,
}

impl ContextAttributes {
    fn bits(self) -> u32 {
        [
            self.alpha,
            self.depth,
            self.stencil,
            self.antialias,
            self.preserve_drawing_buffer,
        ]
        .iter()
        .enumerate()
        .fold(0, |bits, (i, &on)| bits | (u32::from(on) << i))
    }

    fn from_bits(bits: u32) -> Result<ContextAttributes, Error> {
        if bits >> 5 != 0 {
            return Err(Error::BadEnum {
                what: "context attributes",
                value: bits,
            });
        }
        let on = |i: u32| bits & (1 << i) != 0;
        Ok(ContextAttributes {
            alpha: on(0),
            depth: on(1),
            stencil: on(2),
            antialias: on(3),
            preserve_drawing_buffer: on(4),
        })
    }
}

/// A shared area of a channel (ADR 0060 section 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    /// Command buffer 0 or 1 ([`COMMAND_BUFFER_SIZE`] bytes).
    CommandBuffer(u8),
    /// The transfer area (uploads over 64 KiB).
    Transfer,
    /// The read area (`readPixels`, canvas reads).
    Read,
}

impl Area {
    fn tag(self) -> u8 {
        match self {
            Area::CommandBuffer(index) => index,
            Area::Transfer => 2,
            Area::Read => 3,
        }
    }

    fn from_tag(tag: u8) -> Result<Area, Error> {
        match tag {
            0 | 1 => Ok(Area::CommandBuffer(tag)),
            2 => Ok(Area::Transfer),
            3 => Ok(Area::Read),
            _ => Err(Error::BadEnum {
                what: "area",
                value: u32::from(tag),
            }),
        }
    }

    /// True if `len` is a size of this area: [`COMMAND_BUFFER_SIZE`] for a
    /// command buffer, a power of two from [`AREA_MIN`] to [`AREA_MAX`]
    /// for the others.
    pub fn allows_len(self, len: u64) -> bool {
        match self {
            Area::CommandBuffer(_) => len == COMMAND_BUFFER_SIZE,
            Area::Transfer | Area::Read => {
                (AREA_MIN..=AREA_MAX).contains(&len) && len.is_power_of_two()
            }
        }
    }
}

/// What a `Read` reads into the read area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadRequest {
    /// `readPixels` of the current read framebuffer.
    Pixels {
        /// The rectangle.
        x: i32,
        /// The rectangle.
        y: i32,
        /// The rectangle.
        width: u32,
        /// The rectangle.
        height: u32,
        /// The format.
        format: PixelFormat,
        /// The type.
        kind: PixelType,
        /// The pack parameters (no image height or image skips).
        pack: PixelStore,
        /// Where the pixels go in the read area.
        offset: u64,
    },
    /// The drawing buffer, resolved, as RGBA rows top first (a canvas
    /// read).
    DrawingBuffer {
        /// Where the pixels go in the read area.
        offset: u64,
    },
    /// `getBufferSubData`: `len` bytes (1 to [`AREA_MAX`]) from
    /// `source_offset` of the buffer `buffer` (the browser's id) of the
    /// context.
    Buffer {
        /// The buffer.
        buffer: u32,
        /// The first byte in the buffer.
        source_offset: u64,
        /// The bytes.
        len: u64,
        /// Where the bytes go in the read area.
        offset: u64,
    },
}

/// The messages from the browser to the GPU process.
#[derive(Clone, Debug, PartialEq)]
pub enum ToGpu {
    /// The first message: the protocol version and the build id.
    Hello { version: u32, build_id: u64 },
    /// A new page channel (control socket only); its socket end comes with
    /// it.
    Open { channel: u32 },
    /// A new context; the frame image file comes with it.
    CreateContext {
        context: u32,
        attributes: ContextAttributes,
        width: u32,
        height: u32,
    },
    /// A new size of the drawing buffer; the new frame image file comes
    /// with it.
    Resize {
        context: u32,
        width: u32,
        height: u32,
    },
    /// The end of a context.
    DestroyContext { context: u32 },
    /// Command buffer `buffer` has `len` bytes of records to run.
    Flush { buffer: u8, len: u32, sequence: u64 },
    /// Present the context's drawing buffer into its frame image.
    Present { context: u32, sequence: u64 },
    /// A read into the read area.
    Read {
        context: u32,
        sequence: u64,
        request: ReadRequest,
    },
    /// A new file for an area of the channel; it comes with the message.
    NewArea { area: Area, len: u64 },
    /// Test only (ADR 0060 section 11): the GPU process aborts, as in a
    /// crash. Exists only with the Cargo feature `gpu-test-commands`, and
    /// the GPU process takes it only when it was started with
    /// `--gpu-test-commands`.
    #[cfg(feature = "gpu-test-commands")]
    TestCrash,
}

/// Why a context was lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LossReason {
    /// `GUILTY_CONTEXT_RESET`.
    Guilty,
    /// `INNOCENT_CONTEXT_RESET`.
    Innocent,
    /// `UNKNOWN_CONTEXT_RESET`.
    Unknown,
    /// The driver gave `OUT_OF_MEMORY`.
    OutOfMemory,
    /// A record of the context did not decode or the safe layer refused it.
    BadCommand,
}

impl LossReason {
    const ALL: [LossReason; 5] = [
        LossReason::Guilty,
        LossReason::Innocent,
        LossReason::Unknown,
        LossReason::OutOfMemory,
        LossReason::BadCommand,
    ];

    fn tag(self) -> u8 {
        LossReason::ALL.iter().position(|r| *r == self).unwrap_or(0) as u8
    }
}

/// What the GPU process reports once its display and first context work.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ready {
    /// `GL_VENDOR` of the driver (for logs; pages see `WebKit`).
    pub vendor: String,
    /// `GL_RENDERER` of the driver (for logs and the tests' check of the
    /// software renderer).
    pub renderer: String,
    /// `GL_VERSION`.
    pub version: String,
    /// `GL_SHADING_LANGUAGE_VERSION`.
    pub glsl: String,
    /// Robust buffer access (always true: no display is taken without it).
    pub robust_access: bool,
    /// The limits of [`LIMITS`], each at most once.
    pub limits: Vec<Limit>,
    /// The shader precision formats, each pair at most once.
    pub precisions: Vec<Precision>,
    /// The sample counts of each renderbuffer format
    /// (`glGetInternalformativ(RENDERBUFFER, format, SAMPLES)`, M23 step
    /// 5b3), each format at most once.
    pub samples: Vec<FormatSamples>,
    /// The extensions that the driver can serve (ADR 0181 section 2; only
    /// those of [`crate::Extension::needs_driver`]).
    pub extensions: crate::ExtensionSet,
    /// `MAX_TEXTURE_MAX_ANISOTROPY_EXT` of the driver; 0 without
    /// `EXT_texture_filter_anisotropic`.
    pub max_anisotropy: f32,
}

/// The sample counts that the driver supports for a renderbuffer format,
/// in its order (largest first).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormatSamples {
    pub format: RenderbufferFormat,
    pub counts: Vec<i32>,
}

/// The result of a query that ended in a flush (`QueryResults`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryResult {
    /// The query's id.
    pub query: u32,
    /// The `serial` of its `EndQuery` record.
    pub serial: u32,
    /// `QUERY_RESULT`.
    pub value: u32,
}

/// The messages from the GPU process to the browser.
#[derive(Clone, Debug, PartialEq)]
pub enum ToBrowser {
    /// The answer to `Hello`.
    Hello { version: u32, build_id: u64 },
    /// The display works.
    Ready(Box<Ready>),
    /// The answer to `CreateContext`: `Ok`, or the reason of the failure.
    ContextCreated {
        context: u32,
        result: Result<(), String>,
    },
    /// A command buffer is free again.
    Consumed { buffer: u8, sequence: u64 },
    /// The GPU finished the commands of a flush (its fence signaled).
    Completed { sequence: u64 },
    /// A present is in the frame image.
    Presented { context: u32, sequence: u64 },
    /// A read is in the read area (`ok` false if it failed).
    ReadDone {
        context: u32,
        sequence: u64,
        ok: bool,
    },
    /// Errors that the driver raised after commands of the context.
    Errors { context: u32, codes: Vec<ErrorCode> },
    /// The driver rejected a program that the checker accepted.
    ProgramFailed {
        context: u32,
        program: u32,
        shader_log: String,
        link_log: String,
    },
    /// A context is lost; `None` for all contexts of the GPU process.
    ContextLost {
        context: Option<u32>,
        reason: LossReason,
    },
    /// The results of queries of the context that ended in a flush, sent
    /// before the flush's `Completed` (at most [`MAX_QUERY_RESULTS`] in a
    /// message).
    QueryResults {
        context: u32,
        results: Vec<QueryResult>,
    },
}

/// The kinds of the headers.
mod kind {
    pub(super) const HELLO: u32 = 1;
    pub(super) const OPEN: u32 = 2;
    pub(super) const CREATE_CONTEXT: u32 = 3;
    pub(super) const RESIZE: u32 = 4;
    pub(super) const DESTROY_CONTEXT: u32 = 5;
    pub(super) const FLUSH: u32 = 6;
    pub(super) const PRESENT: u32 = 7;
    pub(super) const READ: u32 = 8;
    pub(super) const NEW_AREA: u32 = 9;
    #[cfg(feature = "gpu-test-commands")]
    pub(super) const TEST_CRASH: u32 = 99;
    pub(super) const HELLO_BACK: u32 = 101;
    pub(super) const READY: u32 = 102;
    pub(super) const CONTEXT_CREATED: u32 = 103;
    pub(super) const CONSUMED: u32 = 104;
    pub(super) const COMPLETED: u32 = 105;
    pub(super) const PRESENTED: u32 = 106;
    pub(super) const READ_DONE: u32 = 107;
    pub(super) const ERRORS: u32 = 108;
    pub(super) const PROGRAM_FAILED: u32 = 109;
    pub(super) const CONTEXT_LOST: u32 = 110;
    pub(super) const QUERY_RESULTS: u32 = 111;
}

/// A side of a drawing buffer: 1 to 16384.
fn read_side(r: &mut Reader<'_>) -> Result<u32, Error> {
    let side = r.u32_max("drawing buffer size", MAX_TEXTURE_SIZE)?;
    if side == 0 {
        return Err(Error::OutOfRange {
            what: "drawing buffer size",
            value: 0,
        });
    }
    Ok(side)
}

fn read_enum<T>(
    r: &mut Reader<'_>,
    what: &'static str,
    from: fn(u32) -> Option<T>,
) -> Result<T, Error> {
    let value = r.u32()?;
    from(value).ok_or(Error::BadEnum { what, value })
}

/// A text of at most `max` bytes for the encoder.
fn check_text(what: &'static str, text: &str, max: usize) -> Result<(), Error> {
    if text.len() > max {
        return Err(Error::TooLong {
            what,
            len: text.len() as u64,
            max: max as u64,
        });
    }
    Ok(())
}

/// The longest prefix of `log` of at most [`MAX_LOG`] bytes that ends on a
/// character boundary.
pub fn cut_log(log: &str) -> &str {
    let mut end = log.len().min(MAX_LOG);
    while !log.is_char_boundary(end) {
        end -= 1;
    }
    &log[..end]
}

fn write_request(w: &mut Writer, request: &ReadRequest) {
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
            w.u8(0);
            w.i32(*x);
            w.i32(*y);
            w.u32(*width);
            w.u32(*height);
            w.u32(format.gl());
            w.u32(kind.gl());
            pack.encode(w);
            w.u64(*offset);
        }
        ReadRequest::DrawingBuffer { offset } => {
            w.u8(1);
            w.u64(*offset);
        }
        ReadRequest::Buffer {
            buffer,
            source_offset,
            len,
            offset,
        } => {
            w.u8(2);
            w.u32(*buffer);
            w.u64(*source_offset);
            w.u64(*len);
            w.u64(*offset);
        }
    }
}

fn read_request(r: &mut Reader<'_>) -> Result<ReadRequest, Error> {
    match r.u8()? {
        0 => {
            let (x, y) = (r.i32()?, r.i32()?);
            let width = r.u32_max("read width", MAX_TEXTURE_SIZE)?;
            let height = r.u32_max("read height", MAX_TEXTURE_SIZE)?;
            let format = read_enum(r, "pixel format", PixelFormat::from_gl)?;
            let kind = read_enum(r, "pixel type", PixelType::from_gl)?;
            let pack = PixelStore::decode(r)?;
            if pack.image_height != 0 || pack.skip_images != 0 {
                return Err(Error::OutOfRange {
                    what: "pack image parameters",
                    value: u64::from(pack.image_height.max(pack.skip_images)),
                });
            }
            Ok(ReadRequest::Pixels {
                x,
                y,
                width,
                height,
                format,
                kind,
                pack,
                offset: r.u64()?,
            })
        }
        1 => Ok(ReadRequest::DrawingBuffer { offset: r.u64()? }),
        2 => {
            let buffer = r.u32()?;
            let source_offset = r.u64()?;
            let len = r.u64()?;
            if source_offset > i32::MAX as u64 || len == 0 || len > AREA_MAX {
                return Err(Error::OutOfRange {
                    what: "buffer read",
                    value: len,
                });
            }
            Ok(ReadRequest::Buffer {
                buffer,
                source_offset,
                len,
                offset: r.u64()?,
            })
        }
        tag => Err(Error::BadEnum {
            what: "read request",
            value: u32::from(tag),
        }),
    }
}

impl Message for ToGpu {
    fn kind(&self) -> u32 {
        match self {
            ToGpu::Hello { .. } => kind::HELLO,
            ToGpu::Open { .. } => kind::OPEN,
            ToGpu::CreateContext { .. } => kind::CREATE_CONTEXT,
            ToGpu::Resize { .. } => kind::RESIZE,
            ToGpu::DestroyContext { .. } => kind::DESTROY_CONTEXT,
            ToGpu::Flush { .. } => kind::FLUSH,
            ToGpu::Present { .. } => kind::PRESENT,
            ToGpu::Read { .. } => kind::READ,
            ToGpu::NewArea { .. } => kind::NEW_AREA,
            #[cfg(feature = "gpu-test-commands")]
            ToGpu::TestCrash => kind::TEST_CRASH,
        }
    }

    fn descriptors(&self) -> usize {
        usize::from(matches!(
            self,
            ToGpu::Open { .. }
                | ToGpu::CreateContext { .. }
                | ToGpu::Resize { .. }
                | ToGpu::NewArea { .. }
        ))
    }

    fn encode(&self) -> Result<Vec<u8>, Error> {
        let mut w = Writer::default();
        match self {
            ToGpu::Hello { version, build_id } => {
                w.u32(*version);
                w.u64(*build_id);
            }
            ToGpu::Open { channel: id } | ToGpu::DestroyContext { context: id } => w.u32(*id),
            ToGpu::CreateContext {
                context,
                attributes,
                width,
                height,
            } => {
                w.u32(*context);
                w.u32(attributes.bits());
                w.u32(*width);
                w.u32(*height);
            }
            ToGpu::Resize {
                context,
                width,
                height,
            } => {
                w.u32(*context);
                w.u32(*width);
                w.u32(*height);
            }
            ToGpu::Flush {
                buffer,
                len,
                sequence,
            } => {
                w.u8(*buffer);
                w.u32(*len);
                w.u64(*sequence);
            }
            ToGpu::Present { context, sequence } => {
                w.u32(*context);
                w.u64(*sequence);
            }
            ToGpu::Read {
                context,
                sequence,
                request,
            } => {
                w.u32(*context);
                w.u64(*sequence);
                write_request(&mut w, request);
            }
            ToGpu::NewArea { area, len } => {
                w.u8(area.tag());
                w.u64(*len);
            }
            #[cfg(feature = "gpu-test-commands")]
            ToGpu::TestCrash => {}
        }
        Ok(w.bytes)
    }

    fn decode(kind: u32, payload: &[u8]) -> Result<ToGpu, Error> {
        let mut r = Reader::new(payload);
        let message = match kind {
            kind::HELLO => ToGpu::Hello {
                version: r.u32()?,
                build_id: r.u64()?,
            },
            kind::OPEN => ToGpu::Open { channel: r.u32()? },
            kind::CREATE_CONTEXT => ToGpu::CreateContext {
                context: r.u32()?,
                attributes: ContextAttributes::from_bits(r.u32()?)?,
                width: read_side(&mut r)?,
                height: read_side(&mut r)?,
            },
            kind::RESIZE => ToGpu::Resize {
                context: r.u32()?,
                width: read_side(&mut r)?,
                height: read_side(&mut r)?,
            },
            kind::DESTROY_CONTEXT => ToGpu::DestroyContext { context: r.u32()? },
            kind::FLUSH => {
                let buffer = r.u8()?;
                if buffer > 1 {
                    return Err(Error::OutOfRange {
                        what: "command buffer",
                        value: u64::from(buffer),
                    });
                }
                ToGpu::Flush {
                    buffer,
                    len: r.u32_max("flush length", COMMAND_BUFFER_SIZE as u32)?,
                    sequence: r.u64()?,
                }
            }
            kind::PRESENT => ToGpu::Present {
                context: r.u32()?,
                sequence: r.u64()?,
            },
            kind::READ => ToGpu::Read {
                context: r.u32()?,
                sequence: r.u64()?,
                request: read_request(&mut r)?,
            },
            kind::NEW_AREA => {
                let area = Area::from_tag(r.u8()?)?;
                let len = r.u64()?;
                if !area.allows_len(len) {
                    return Err(Error::OutOfRange {
                        what: "area size",
                        value: len,
                    });
                }
                ToGpu::NewArea { area, len }
            }
            #[cfg(feature = "gpu-test-commands")]
            kind::TEST_CRASH => ToGpu::TestCrash,
            other => return Err(Error::UnknownMessage(other)),
        };
        r.finish()?;
        Ok(message)
    }
}

fn encode_ready(w: &mut Writer, ready: &Ready) -> Result<(), Error> {
    for (what, text) in [
        ("vendor", &ready.vendor),
        ("renderer", &ready.renderer),
        ("version", &ready.version),
        ("shading language version", &ready.glsl),
    ] {
        check_text(what, text, MAX_TEXT)?;
        w.str(text);
    }
    w.bool(ready.robust_access);
    w.u32(ready.limits.len() as u32);
    for limit in &ready.limits {
        w.u32(limit.pname);
        match limit.values {
            LimitValues::Integer(values) => values.iter().for_each(|&v| w.i64(v)),
            LimitValues::Float(values) => values.iter().for_each(|&v| w.f64(v)),
        }
    }
    w.u32(ready.precisions.len() as u32);
    for precision in &ready.precisions {
        w.u32(precision.shader.gl());
        w.u32(precision.precision);
        w.i32(precision.range[0]);
        w.i32(precision.range[1]);
        w.i32(precision.bits);
    }
    w.u32(ready.samples.len() as u32);
    for entry in &ready.samples {
        if entry.counts.len() > MAX_SAMPLE_COUNTS as usize {
            return Err(Error::TooLong {
                what: "sample counts",
                len: entry.counts.len() as u64,
                max: u64::from(MAX_SAMPLE_COUNTS),
            });
        }
        w.u32(entry.format.gl());
        w.u32(entry.counts.len() as u32);
        entry.counts.iter().for_each(|&c| w.i32(c));
    }
    w.u64(ready.extensions.bits());
    w.f64(f64::from(ready.max_anisotropy));
    Ok(())
}

fn decode_ready(r: &mut Reader<'_>) -> Result<Ready, Error> {
    let mut ready = Ready {
        vendor: r.str("vendor", MAX_TEXT)?.to_owned(),
        renderer: r.str("renderer", MAX_TEXT)?.to_owned(),
        version: r.str("version", MAX_TEXT)?.to_owned(),
        glsl: r.str("shading language version", MAX_TEXT)?.to_owned(),
        robust_access: r.bool()?,
        ..Ready::default()
    };
    let count = r.u32_max("limits", LIMITS.len() as u32)?;
    for _ in 0..count {
        let pname = r.u32()?;
        let query = limit_query(pname).ok_or(Error::BadEnum {
            what: "limit",
            value: pname,
        })?;
        if ready.limits.iter().any(|l| l.pname == pname) {
            return Err(Error::Duplicate("limit"));
        }
        let values = match query.kind {
            LimitKind::Integer => LimitValues::Integer([r.i64()?, r.i64()?]),
            LimitKind::Float => LimitValues::Float([r.f64()?, r.f64()?]),
        };
        ready.limits.push(Limit { pname, values });
    }
    let count = r.u32_max("precisions", 12)?;
    for _ in 0..count {
        let shader = read_enum(r, "shader type", ShaderKind::from_gl)?;
        let precision = r.u32()?;
        if !PRECISION_TYPES.contains(&precision) {
            return Err(Error::BadEnum {
                what: "precision",
                value: precision,
            });
        }
        if ready
            .precisions
            .iter()
            .any(|p| p.shader == shader && p.precision == precision)
        {
            return Err(Error::Duplicate("precision"));
        }
        ready.precisions.push(Precision {
            shader,
            precision,
            range: [r.i32()?, r.i32()?],
            bits: r.i32()?,
        });
    }
    let count = r.u32_max("sample formats", RenderbufferFormat::ALL.len() as u32)?;
    for _ in 0..count {
        let format = read_enum(r, "renderbuffer format", RenderbufferFormat::from_gl)?;
        if ready.samples.iter().any(|s| s.format == format) {
            return Err(Error::Duplicate("sample format"));
        }
        let len = r.u32_max("sample counts", MAX_SAMPLE_COUNTS)?;
        let counts = (0..len).map(|_| r.i32()).collect::<Result<_, _>>()?;
        ready.samples.push(FormatSamples { format, counts });
    }
    ready.extensions = crate::ExtensionSet::from_bits(r.u64()?);
    let anisotropy = r.f64()?;
    if !(0.0..=MAX_ANISOTROPY).contains(&anisotropy) {
        return Err(Error::OutOfRange {
            what: "maximum anisotropy",
            value: anisotropy.to_bits(),
        });
    }
    #[allow(clippy::cast_possible_truncation, reason = "at most MAX_ANISOTROPY")]
    {
        ready.max_anisotropy = anisotropy as f32;
    }
    Ok(ready)
}

impl Message for ToBrowser {
    fn kind(&self) -> u32 {
        match self {
            ToBrowser::Hello { .. } => kind::HELLO_BACK,
            ToBrowser::Ready(_) => kind::READY,
            ToBrowser::ContextCreated { .. } => kind::CONTEXT_CREATED,
            ToBrowser::Consumed { .. } => kind::CONSUMED,
            ToBrowser::Completed { .. } => kind::COMPLETED,
            ToBrowser::Presented { .. } => kind::PRESENTED,
            ToBrowser::ReadDone { .. } => kind::READ_DONE,
            ToBrowser::Errors { .. } => kind::ERRORS,
            ToBrowser::ProgramFailed { .. } => kind::PROGRAM_FAILED,
            ToBrowser::ContextLost { .. } => kind::CONTEXT_LOST,
            ToBrowser::QueryResults { .. } => kind::QUERY_RESULTS,
        }
    }

    fn descriptors(&self) -> usize {
        0
    }

    fn encode(&self) -> Result<Vec<u8>, Error> {
        let mut w = Writer::default();
        match self {
            ToBrowser::Hello { version, build_id } => {
                w.u32(*version);
                w.u64(*build_id);
            }
            ToBrowser::Ready(ready) => encode_ready(&mut w, ready)?,
            ToBrowser::ContextCreated { context, result } => {
                w.u32(*context);
                match result {
                    Ok(()) => w.u8(0),
                    Err(reason) => {
                        check_text("failure reason", reason, MAX_TEXT)?;
                        w.u8(1);
                        w.str(reason);
                    }
                }
            }
            ToBrowser::Consumed { buffer, sequence } => {
                w.u8(*buffer);
                w.u64(*sequence);
            }
            ToBrowser::Completed { sequence } => w.u64(*sequence),
            ToBrowser::Presented { context, sequence } => {
                w.u32(*context);
                w.u64(*sequence);
            }
            ToBrowser::ReadDone {
                context,
                sequence,
                ok,
            } => {
                w.u32(*context);
                w.u64(*sequence);
                w.bool(*ok);
            }
            ToBrowser::Errors { context, codes } => {
                if codes.len() > ErrorCode::ALL.len() {
                    return Err(Error::TooLong {
                        what: "error codes",
                        len: codes.len() as u64,
                        max: ErrorCode::ALL.len() as u64,
                    });
                }
                w.u32(*context);
                w.u32(codes.len() as u32);
                for code in codes {
                    w.u32(code.gl());
                }
            }
            ToBrowser::ProgramFailed {
                context,
                program,
                shader_log,
                link_log,
            } => {
                check_text("shader log", shader_log, MAX_LOG)?;
                check_text("link log", link_log, MAX_LOG)?;
                w.u32(*context);
                w.u32(*program);
                w.str(shader_log);
                w.str(link_log);
            }
            ToBrowser::ContextLost { context, reason } => {
                w.u32(context.unwrap_or(0));
                w.u8(reason.tag());
            }
            ToBrowser::QueryResults { context, results } => {
                if results.len() > MAX_QUERY_RESULTS {
                    return Err(Error::TooLong {
                        what: "query results",
                        len: results.len() as u64,
                        max: MAX_QUERY_RESULTS as u64,
                    });
                }
                w.u32(*context);
                w.u32(results.len() as u32);
                for result in results {
                    w.u32(result.query);
                    w.u32(result.serial);
                    w.u32(result.value);
                }
            }
        }
        Ok(w.bytes)
    }

    fn decode(kind: u32, payload: &[u8]) -> Result<ToBrowser, Error> {
        let mut r = Reader::new(payload);
        let message = match kind {
            kind::HELLO_BACK => ToBrowser::Hello {
                version: r.u32()?,
                build_id: r.u64()?,
            },
            kind::READY => ToBrowser::Ready(Box::new(decode_ready(&mut r)?)),
            kind::CONTEXT_CREATED => {
                let context = r.u32()?;
                let result = match r.u8()? {
                    0 => Ok(()),
                    1 => Err(r.str("failure reason", MAX_TEXT)?.to_owned()),
                    tag => {
                        return Err(Error::BadEnum {
                            what: "context result",
                            value: u32::from(tag),
                        });
                    }
                };
                ToBrowser::ContextCreated { context, result }
            }
            kind::CONSUMED => {
                let buffer = r.u8()?;
                if buffer > 1 {
                    return Err(Error::OutOfRange {
                        what: "command buffer",
                        value: u64::from(buffer),
                    });
                }
                ToBrowser::Consumed {
                    buffer,
                    sequence: r.u64()?,
                }
            }
            kind::COMPLETED => ToBrowser::Completed { sequence: r.u64()? },
            kind::PRESENTED => ToBrowser::Presented {
                context: r.u32()?,
                sequence: r.u64()?,
            },
            kind::READ_DONE => ToBrowser::ReadDone {
                context: r.u32()?,
                sequence: r.u64()?,
                ok: r.bool()?,
            },
            kind::ERRORS => {
                let context = r.u32()?;
                let count = r.u32_max("error codes", ErrorCode::ALL.len() as u32)?;
                let codes = (0..count)
                    .map(|_| read_enum(&mut r, "error code", ErrorCode::from_gl))
                    .collect::<Result<_, _>>()?;
                ToBrowser::Errors { context, codes }
            }
            kind::PROGRAM_FAILED => ToBrowser::ProgramFailed {
                context: r.u32()?,
                program: r.u32()?,
                shader_log: r.str("shader log", MAX_LOG)?.to_owned(),
                link_log: r.str("link log", MAX_LOG)?.to_owned(),
            },
            kind::CONTEXT_LOST => {
                let context = r.u32()?;
                let tag = r.u8()?;
                let reason = *LossReason::ALL
                    .get(usize::from(tag))
                    .ok_or(Error::BadEnum {
                        what: "loss reason",
                        value: u32::from(tag),
                    })?;
                ToBrowser::ContextLost {
                    context: (context != 0).then_some(context),
                    reason,
                }
            }
            kind::QUERY_RESULTS => {
                let context = r.u32()?;
                let count = r.u32_max("query results", MAX_QUERY_RESULTS as u32)?;
                let results = (0..count)
                    .map(|_| {
                        Ok(QueryResult {
                            query: r.u32()?,
                            serial: r.u32()?,
                            value: r.u32()?,
                        })
                    })
                    .collect::<Result<_, Error>>()?;
                ToBrowser::QueryResults { context, results }
            }
            other => return Err(Error::UnknownMessage(other)),
        };
        r.finish()?;
        Ok(message)
    }
}

#[cfg(test)]
mod tests {
    use super::{Message, ToGpu};
    #[cfg(not(feature = "gpu-test-commands"))]
    use crate::Error;

    /// The test-only message exists only with the Cargo feature; without
    /// it, its kind is unknown.
    #[test]
    fn the_test_crash_message_needs_the_feature() {
        let decoded = ToGpu::decode(99, &[]);
        #[cfg(feature = "gpu-test-commands")]
        {
            assert_eq!(decoded.ok(), Some(ToGpu::TestCrash));
            assert_eq!(ToGpu::TestCrash.kind(), 99);
            assert_eq!(ToGpu::TestCrash.descriptors(), 0);
            assert!(ToGpu::decode(99, &[0]).is_err(), "no payload");
        }
        #[cfg(not(feature = "gpu-test-commands"))]
        assert!(matches!(decoded, Err(Error::UnknownMessage(99))));
    }
}
