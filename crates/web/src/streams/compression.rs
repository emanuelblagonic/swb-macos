//! `CompressionStream` and `DecompressionStream` (Compression Standard,
//! <https://compression.spec.whatwg.org/>): transform streams over the codecs
//! of `deflate.rs`. The messages and the sizes of the output chunks are
//! Chromium 148's (`tools/probes/streams-compression.json`).
//!
//! Like the text streams, each object owns a `TransformStream` with the object
//! as its transformer (`Transformer::Codec`).
//!
//! **Bounds.** A decompression stream gives its output one chunk of 64 KiB at
//! a time and waits for the readable side to have room (the back pressure of
//! the transform stream) before it makes the next one, as Chromium does
//! (measured: with 64 MiB of output and no reader, the write stays pending).
//! A small input that expands a thousand times is never held as a whole: the
//! memory is the input chunk (at most [`MAX_DECODE_BYTES`], which the page
//! made) and one output chunk. A compression stream gives all the output of
//! an input chunk at once: it is about as large as the chunk.

use swb_js::{
    Gc, GenericData, Object, ReactionKind, Runtime, Slots, ThrowKind, Tracer, Value, VmError,
    VmResult,
};

use super::deflate::{Compressor, Decompressor, Defect, Format, Step};
use super::transform_stream as ts;
use super::writable_stream::{self as ws, WritableState};
use super::{Pair, data_mut, new_internal, realm_of};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::state::WebState;
use crate::text_codec::{self, MAX_DECODE_BYTES, NOT_A_BUFFER};

/// The memory of a codec, about, for the garbage collector: the window and
/// the tables of `flate2`.
const COMPRESSOR_SIZE: usize = 320 << 10;
const DECOMPRESSOR_SIZE: usize = 48 << 10;

enum Codec {
    Compress(Box<Compressor>),
    Decompress(Box<Decompressor>),
}

/// The data of both interfaces.
struct CompressionData {
    /// The transform (set right after the object is made).
    transform: Option<Gc<Object>>,
    codec: Codec,
    /// The output chunk of a decompression that waits for the back pressure
    /// to go before it is enqueued.
    held: Option<Vec<u8>>,
}

impl GenericData for CompressionData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(transform) = self.transform {
            tracer.object(transform);
        }
    }

    fn heap_size(&self) -> usize {
        match &self.codec {
            Codec::Compress(_) => COMPRESSOR_SIZE,
            Codec::Decompress(codec) => {
                DECOMPRESSOR_SIZE + codec.pending() + self.held.as_ref().map_or(0, Vec::len)
            }
        }
    }
}

/// Chromium's messages of a resizable buffer, or a view of one, as a chunk.
const RESIZABLE_VIEW: &str = "The provided ArrayBufferView value must not be resizable.";
const RESIZABLE_BUFFER: &str = "The provided ArrayBuffer value must not be resizable.";

/// What a chunk is, as far as a resizable buffer is concerned.
enum Resizable {
    No,
    Buffer,
    View,
}

/// Whether `chunk` is a resizable `ArrayBuffer`, or a view of one.
fn resizable(rt: &mut Runtime, chunk: Value) -> VmResult<Resizable> {
    let Value::Object(object) = chunk else {
        return Ok(Resizable::No);
    };
    let is_resizable = |slots: Slots| {
        matches!(
            slots,
            Slots::ArrayBuffer {
                max_byte_length: Some(_),
                ..
            }
        )
    };
    Ok(match rt.slots_of(object)? {
        Slots::ArrayBuffer {
            max_byte_length: Some(_),
            ..
        } => Resizable::Buffer,
        Slots::View { buffer, .. } if is_resizable(rt.slots_of(buffer)?) => Resizable::View,
        _ => Resizable::No,
    })
}

/// A new object of either interface.
fn construct(cx: &mut Cx<'_>, format: &str, codec: fn(Format) -> Codec) -> b::Result<Gc<Object>> {
    let format = Format::from_name(format).ok_or_else(|| {
        Exception::type_error(format!("Unsupported compression format: '{format}'"))
    })?;
    let data = cx.rt.alloc_host_data(CompressionData {
        transform: None,
        codec: codec(format),
        held: None,
    })?;
    let object = cx.new_instance::<WebState>(data)?;
    let realm = cx.realm();
    let transform = ts::set_up_for(cx.rt, realm, object, ts::Transformer::Codec)?;
    data_mut::<CompressionData>(cx.rt, object)?.transform = Some(transform);
    Ok(object)
}

fn transform_of(rt: &mut Runtime, owner: Gc<Object>) -> VmResult<Gc<Object>> {
    data_mut::<CompressionData>(rt, owner)?
        .transform
        .ok_or(VmError::invariant(
            "a compression stream without its transform",
        ))
}

/// "Compress and enqueue a chunk" and "decompress and enqueue a chunk". A
/// promise.
pub(crate) fn transform(rt: &mut Runtime, owner: Gc<Object>, chunk: Value) -> VmResult<Gc<Object>> {
    let Some((buffer, offset, length)) = text_codec::buffer_source_range(rt, chunk)? else {
        return reject(rt, owner, ThrowKind::TypeError, NOT_A_BUFFER);
    };
    match resizable(rt, chunk)? {
        Resizable::View => return reject(rt, owner, ThrowKind::TypeError, RESIZABLE_VIEW),
        Resizable::Buffer => return reject(rt, owner, ThrowKind::TypeError, RESIZABLE_BUFFER),
        Resizable::No => {}
    }
    if length > MAX_DECODE_BYTES {
        let message =
            format!("The chunk of {length} bytes is too large (the limit is {MAX_DECODE_BYTES}).");
        return reject(rt, owner, ThrowKind::RangeError, &message);
    }
    let bytes = rt.buffer_range(buffer, offset, length)?;
    match &mut data_mut::<CompressionData>(rt, owner)?.codec {
        Codec::Compress(codec) => {
            let chunks = codec.push(&bytes);
            enqueue_all(rt, owner, chunks)
        }
        Codec::Decompress(codec) => {
            codec.feed(bytes);
            let realm = realm_of(rt, owner);
            let promise = rt.new_pending_promise(realm)?;
            pump(rt, owner, promise)?;
            Ok(promise)
        }
    }
}

/// "Compress flush and enqueue" and "decompress flush and enqueue". A promise.
pub(crate) fn flush(rt: &mut Runtime, owner: Gc<Object>) -> VmResult<Gc<Object>> {
    match &mut data_mut::<CompressionData>(rt, owner)?.codec {
        Codec::Compress(codec) => {
            let chunks = codec.finish();
            enqueue_all(rt, owner, chunks)
        }
        Codec::Decompress(codec) => match codec.finish() {
            None => {
                let realm = realm_of(rt, owner);
                super::resolved_undefined(rt, realm)
            }
            Some(defect) => reject_defect(rt, owner, defect),
        },
    }
}

/// Enqueues `chunks`, then gives a promise: resolved, or rejected if the
/// readable side takes no more.
fn enqueue_all(rt: &mut Runtime, owner: Gc<Object>, chunks: Vec<Vec<u8>>) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, owner);
    let transform = transform_of(rt, owner)?;
    for bytes in chunks {
        let chunk = super::body_source::uint8_array(rt, realm, bytes)?;
        if let Err(exception) = ts::enqueue_into(rt, transform, chunk) {
            let value = super::exception_value(rt, exception)?;
            return super::rejected(rt, realm, value);
        }
    }
    super::resolved_undefined(rt, realm)
}

/// What a decompression waits for: the stream and the promise of the
/// transform of the input chunk that it works on.
type Wait = Pair;

/// Makes the output of the input chunk of a decompression stream, one chunk
/// at a time, and settles `promise` when the input is used up, a defect
/// ends it or the readable side is gone. A chunk that finds back pressure
/// waits for it to go before it is enqueued ([`resume`] goes on), so the
/// last chunk of an input chunk does not wait for a read after it.
fn pump(rt: &mut Runtime, owner: Gc<Object>, promise: Gc<Object>) -> VmResult<()> {
    let realm = realm_of(rt, owner);
    let transform = transform_of(rt, owner)?;
    loop {
        let data = data_mut::<CompressionData>(rt, owner)?;
        let step = match (data.held.take(), &mut data.codec) {
            (Some(bytes), _) => Step::Chunk(bytes),
            (None, Codec::Decompress(codec)) => codec.next(),
            (None, Codec::Compress(_)) => {
                return Err(VmError::invariant("a pump of a compressor"));
            }
        };
        match step {
            Step::NeedInput => return rt.resolve_pending_promise(promise, Value::Undefined),
            Step::Defect(defect) => {
                let error = defect_error(rt, defect)?;
                return rt.reject_pending_promise(promise, error);
            }
            Step::Chunk(bytes) => {
                if let Some(change) = ts::backpressure_wait(rt, transform)? {
                    data_mut::<CompressionData>(rt, owner)?.held = Some(bytes);
                    let wait = new_internal(
                        rt,
                        realm,
                        Wait {
                            target: promise,
                            source: owner,
                        },
                    )?;
                    return rt.upon_settlement(change, resume, wait.into());
                }
                let chunk = super::body_source::uint8_array(rt, realm, bytes)?;
                if let Err(exception) = ts::enqueue_into(rt, transform, chunk) {
                    let value = super::exception_value(rt, exception)?;
                    return rt.reject_pending_promise(promise, value);
                }
            }
        }
    }
}

/// The back pressure of the transform changed: the decompression goes on
/// unless the writable side is erroring (the readable side was cancelled or
/// the stream errored).
fn resume(rt: &mut Runtime, data: Value, kind: ReactionKind, value: Value) -> VmResult<Value> {
    let Value::Object(wait) = data else {
        return Ok(Value::Undefined);
    };
    let Wait {
        target: promise,
        source: owner,
    } = *data_mut::<Wait>(rt, wait)?;
    if kind == ReactionKind::Reject {
        data_mut::<CompressionData>(rt, owner)?.held = None;
        rt.reject_pending_promise(promise, value)?;
        return Ok(Value::Undefined);
    }
    let transform = transform_of(rt, owner)?;
    let writable = ts::writable_of(rt, transform)?;
    let state = ws::data(rt, writable)?;
    if state.state == WritableState::Erroring {
        let error = state.stored_error;
        data_mut::<CompressionData>(rt, owner)?.held = None;
        rt.reject_pending_promise(promise, error)?;
        return Ok(Value::Undefined);
    }
    pump(rt, owner, promise)?;
    Ok(Value::Undefined)
}

/// The message of an error of an algorithm: Chromium puts the name of the
/// method of the writer before it when the algorithm runs synchronously
/// inside the call of `write()` or `close()` (measured, case
/// `decompression-errors` of `tools/probes/streams-compression.json`: the
/// first write and a write behind another one run later, and a pipe calls
/// no method of a page).
fn with_context(rt: &Runtime, message: &str) -> String {
    match crate::state::state(rt).ok().and_then(|s| s.writer_call) {
        Some(method) => {
            format!("Failed to execute '{method}' on 'WritableStreamDefaultWriter': {message}")
        }
        None => message.to_owned(),
    }
}

/// The `TypeError` for a defect of the data.
fn defect_error(rt: &mut Runtime, defect: Defect) -> VmResult<Value> {
    let message = match defect {
        Defect::Junk => "Junk found after end of compressed data.".to_owned(),
        Defect::Truncated => "Compressed input was truncated.".to_owned(),
        Defect::Invalid(reason) => format!("The compressed data was not valid: {reason}."),
    };
    Ok(rt
        .new_error(ThrowKind::TypeError, &with_context(rt, &message))?
        .into())
}

/// A promise rejected with the error of `defect`.
fn reject_defect(rt: &mut Runtime, owner: Gc<Object>, defect: Defect) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, owner);
    let error = defect_error(rt, defect)?;
    super::rejected(rt, realm, error)
}

fn reject(
    rt: &mut Runtime,
    owner: Gc<Object>,
    kind: ThrowKind,
    message: &str,
) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, owner);
    let error = rt.new_error(kind, &with_context(rt, message))?;
    super::rejected(rt, realm, error.into())
}

fn transform_of_this(rt: &mut Runtime, this: Platform) -> b::Result<Gc<Object>> {
    b::glue::generic_data_mut::<CompressionData>(rt, this)?;
    Ok(transform_of(rt, this.object)?)
}

impl g::compression_stream::CompressionStreamImpl for WebState {
    fn constructor(cx: &mut Cx<'_>, format: String) -> b::Result<Gc<Object>> {
        construct(cx, &format, |format| {
            Codec::Compress(Box::new(Compressor::new(format)))
        })
    }

    fn readable(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let transform = transform_of_this(cx.rt, this)?;
        Ok(ts::readable_of(cx.rt, transform)?)
    }

    fn writable(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let transform = transform_of_this(cx.rt, this)?;
        Ok(ts::writable_of(cx.rt, transform)?)
    }
}

impl g::decompression_stream::DecompressionStreamImpl for WebState {
    fn constructor(cx: &mut Cx<'_>, format: String) -> b::Result<Gc<Object>> {
        construct(cx, &format, |format| {
            Codec::Decompress(Box::new(Decompressor::new(format)))
        })
    }

    fn readable(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let transform = transform_of_this(cx.rt, this)?;
        Ok(ts::readable_of(cx.rt, transform)?)
    }

    fn writable(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let transform = transform_of_this(cx.rt, this)?;
        Ok(ts::writable_of(cx.rt, transform)?)
    }
}
