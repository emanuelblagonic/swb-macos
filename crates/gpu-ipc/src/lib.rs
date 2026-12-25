//! The protocol between the browser and its GPU process (ADR 0060
//! sections 2 and 3). No `unsafe` code: the browser never maps a shared
//! file; the GPU process maps them through `swb-gl-ffi`.
//!
//! - `message.rs`: the messages on the sockets, [`ToGpu`] and
//!   [`ToBrowser`], with [`PROTOCOL_VERSION`] and [`BUILD_ID`] in `Hello`.
//! - `socket.rs`: the framing of messages and descriptors on a Unix stream
//!   socket ([`send`], [`receive`]).
//! - `command/`: the command records of a command buffer (`mod.rs`: the
//!   records and their limits; `encode.rs`: the browser's [`Encoder`];
//!   `decode.rs`: the GPU process's checking [`Decoder`]).
//! - `enums.rs`: the OpenGL ES values that the protocol allows.
//! - `shared.rs`: the browser's shared files ([`SharedFile`]) and the
//!   sizes of the areas.
//! - `limits.rs`: the limits of `Ready`.
//! - `pixels.rs`: the bytes of a pixel transfer (OpenGL ES 3.0.6 §3.7.2).
//! - `wire.rs`: the helpers of the codecs (the writer and the reader of the
//!   little endian fields).
//! - `host/`: the browser's side of the GPU process: [`GpuHost`] (the
//!   process, its start, ends and restarts) and [`Channel`] (one page's
//!   connection, its contexts and deadlines).
//!
//! Every decoder treats its input as hostile: a malformed message, record
//! or file gives an [`Error`], never a panic. The GPU process ends the
//! context of a bad record and the channel of a bad message; the browser
//! treats a bad message from the GPU process as its crash (ADR 0060
//! section 5).
//!
//! The GPU process itself is the crate `swb-gpu`.

mod command;
mod compressed;
mod enums;
mod extensions;
mod host;
mod limits;
mod message;
mod pixels;
mod shared;
mod socket;
mod wire;

pub use command::{
    BufferSource, ClearValue, Command, DRAWING_FORMATS, Data, Decoder, Encoder, ExtCommand,
    FeedbackCommand, INLINE_DATA_MAX, IdKind, Ids, MAX_3D_TEXTURE_SIZE, MAX_DRAW_BUFFERS,
    MAX_FEEDBACK_BUFFERS, MAX_FEEDBACK_NAME, MAX_SAMPLES, MAX_STRIDE, MAX_TEXTURE_SIZE,
    MAX_TEXTURE_UNITS, MAX_UNIFORM_ELEMENTS, MAX_UNIFORM_NAME, MAX_UNIFORMS, MAX_VERTEX_ATTRIBS,
    PixelStore, UniformName, UniformValues, Vec4Value, decode_uniform_names, decode_varying_names,
    encode_uniform_names, encode_varying_names,
};
pub use compressed::CompressedFormat;
pub use enums::{
    Attachment, AttribType, BlendEquation, BlendFactor, BufferTarget, BufferUsage, CLEAR_BITS,
    Capability, ColorBuffer, CompareFunc, DrawMode, ErrorCode, Face, FeedbackMode,
    FramebufferTarget, FrontFace, HintMode, HintTarget, ImageTarget, IndexType, InternalFormat,
    PixelFormat, PixelType, QueryTarget, RenderbufferFormat, ShaderKind, SizedFormat,
    StencilAction, TextureImageTarget, TextureParameter, TextureTarget, UnsizedFormat,
};
pub use extensions::{Extension, ExtensionSet};
pub use host::{
    Channel, DEADLINE, Event, GPU_BINARY_ENV, GpuHost, HostConfig, HostError, Loss, PageAccount,
    TEST_DEADLINE, TEST_EGL_VENDOR_FILE_ENV, browser_binary, mesa_vendor_file, test_binary,
};
pub use limits::{
    LIMITS, Limit, LimitKind, LimitQuery, LimitValues, PRECISION_TYPES, Precision, limit_query,
};
pub use message::{
    Area, ContextAttributes, FormatSamples, LossReason, MAX_LOG, MAX_QUERY_RESULTS, MAX_TEXT,
    Message, QueryResult, ReadRequest, Ready, ToBrowser, ToGpu, cut_log,
};
pub use pixels::{group_size, strides, transfer_size};
pub use shared::{
    AREA_MAX, COMMAND_BUFFER_SIZE, SharedFile, area_for, area_size, check_received_file,
    frame_image_size, upload_parts,
};
pub use socket::{Received, receive, receive_frame, send, send_frame, send_raw};

include!(concat!(env!("OUT_DIR"), "/build_id.rs"));

/// The version of the protocol; `Hello` carries it both ways.
pub const PROTOCOL_VERSION: u32 = 1;

/// The errors of decoding, encoding, framing and shared files.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A field or a record needs more bytes than there are.
    #[error("truncated: {needed} bytes needed, {available} available")]
    Truncated {
        /// The bytes needed.
        needed: u64,
        /// The bytes there.
        available: u64,
    },
    /// A payload or a record has bytes after its last field.
    #[error("{0} bytes after the last field")]
    TrailingBytes(u64),
    /// A length is over the protocol's maximum.
    #[error("{what}: {len} over the maximum {max}")]
    TooLong {
        /// What the length is of.
        what: &'static str,
        /// The length.
        len: u64,
        /// The maximum.
        max: u64,
    },
    /// A text is not UTF-8 or has a character that it may not have.
    #[error("{0}: not a valid text")]
    BadText(&'static str),
    /// A number is outside its range.
    #[error("{what}: {value} out of range")]
    OutOfRange {
        /// What the number is.
        what: &'static str,
        /// The number.
        value: u64,
    },
    /// An enum outside the protocol's set.
    #[error("{what}: {value:#x} is not allowed")]
    BadEnum {
        /// What the enum is.
        what: &'static str,
        /// The value.
        value: u32,
    },
    /// A record of an unknown operation.
    #[error("unknown command {0}")]
    UnknownCommand(u32),
    /// A message of an unknown kind (or of the other direction).
    #[error("unknown message kind {0}")]
    UnknownMessage(u32),
    /// An id that does not exist.
    #[error("{kind:?} {id} does not exist")]
    UnknownId {
        /// The kind of the id.
        kind: IdKind,
        /// The id.
        id: u32,
    },
    /// The id of a new object is 0 or already in use.
    #[error("{kind:?} {id} cannot be a new id")]
    IdInUse {
        /// The kind of the id.
        kind: IdKind,
        /// The id.
        id: u32,
    },
    /// A range outside an area or a file.
    #[error("range {offset}+{len} outside an area of {area} bytes")]
    OutsideArea {
        /// The start.
        offset: u64,
        /// The length.
        len: u64,
        /// The size of the area.
        area: u64,
    },
    /// A list has the same entry twice.
    #[error("duplicate {0}")]
    Duplicate(&'static str),
    /// The command buffer has no room for the record.
    #[error("the command buffer is full")]
    Full,
    /// A header announces, or a sender has, a payload over 64 KiB.
    #[error("a payload of {0} bytes is over 64 KiB")]
    PayloadTooLarge(u64),
    /// A message came with another number of descriptors than it has.
    #[error("{received} descriptors with a message that has {expected}")]
    Descriptors {
        /// The descriptors of the message.
        expected: usize,
        /// The descriptors that came.
        received: usize,
    },
    /// More descriptors than a message can bring.
    #[error("too many descriptors")]
    TooManyDescriptors,
    /// The other end closed the socket between messages.
    #[error("the socket was closed")]
    Closed,
    /// A shared file is not a memfd sealed against shrinking and growing.
    #[error("the shared file is not sealed")]
    NotSealed,
    /// A shared file does not have the size of the message.
    #[error("the shared file has {actual} bytes, not {expected}")]
    FileSize {
        /// The size of the message.
        expected: u64,
        /// The size of the file.
        actual: i64,
    },
    /// A system call failed.
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
}
