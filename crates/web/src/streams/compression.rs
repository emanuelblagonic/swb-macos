//! `CompressionStream` and `DecompressionStream` (Compression Standard,
//! <https://compression.spec.whatwg.org/>): transform streams over the codecs
//! of `deflate.rs`. The messages are those of Chrome 159.
//!
//! Like the text streams, each object owns a `TransformStream` with the object
//! as its transformer.

use swb_js::{Gc, GenericData, Object, Runtime, ThrowKind, Tracer, Value, VmError, VmResult};

use super::deflate::{Compressor, Decompressor, Defect, Format};
use super::transform_stream as ts;
use super::{data_mut, realm_of};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::state::WebState;
use crate::text_codec::{self, MAX_DECODE_BYTES};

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
}

impl GenericData for CompressionData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(transform) = self.transform {
            tracer.object(transform);
        }
    }

    fn heap_size(&self) -> usize {
        match self.codec {
            Codec::Compress(_) => COMPRESSOR_SIZE,
            Codec::Decompress(_) => DECOMPRESSOR_SIZE,
        }
    }
}

/// A new object of either interface.
fn construct(cx: &mut Cx<'_>, format: &str, codec: fn(Format) -> Codec) -> b::Result<Gc<Object>> {
    let format = Format::from_name(format).ok_or_else(|| {
        Exception::type_error(format!("Unsupported compression format: '{format}'"))
    })?;
    let data = cx.rt.alloc_host_data(CompressionData {
        transform: None,
        codec: codec(format),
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
        return reject(rt, owner, ThrowKind::TypeError, text_codec::NOT_A_BUFFER);
    };
    if length > MAX_DECODE_BYTES {
        let message =
            format!("The chunk of {length} bytes is too large (the limit is {MAX_DECODE_BYTES}).");
        return reject(rt, owner, ThrowKind::RangeError, &message);
    }
    let bytes = rt.buffer_range(buffer, offset, length)?;
    let (chunks, defect) = match &mut data_mut::<CompressionData>(rt, owner)?.codec {
        Codec::Compress(codec) => (codec.push(&bytes), None),
        Codec::Decompress(codec) => codec.push(&bytes),
    };
    settle(rt, owner, chunks, defect)
}

/// "Compress flush and enqueue" and "decompress flush and enqueue". A promise.
pub(crate) fn flush(rt: &mut Runtime, owner: Gc<Object>) -> VmResult<Gc<Object>> {
    let (chunks, defect) = match &mut data_mut::<CompressionData>(rt, owner)?.codec {
        Codec::Compress(codec) => (codec.finish(), None),
        Codec::Decompress(codec) => (Vec::new(), codec.finish()),
    };
    settle(rt, owner, chunks, defect)
}

/// Enqueues `chunks`, then gives a promise: resolved, or rejected if the data
/// have a `defect` or the readable side takes no more.
fn settle(
    rt: &mut Runtime,
    owner: Gc<Object>,
    chunks: Vec<Vec<u8>>,
    defect: Option<Defect>,
) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, owner);
    let transform = transform_of(rt, owner)?;
    for bytes in chunks {
        let chunk = super::body_source::uint8_array(rt, realm, bytes)?;
        if let Err(exception) = ts::enqueue_into(rt, transform, chunk) {
            let value = super::exception_value(rt, exception)?;
            return super::rejected(rt, realm, value);
        }
    }
    let message = match defect {
        None => return super::resolved_undefined(rt, realm),
        Some(Defect::Junk) => "Junk found after end of compressed data.",
        Some(Defect::Truncated) => "Compressed input was truncated.",
        Some(Defect::TooLarge) => "The decompressed data of the chunk are too large.",
        Some(Defect::Invalid(reason)) => {
            let message = format!("The compressed data was not valid: {reason}.");
            return reject(rt, owner, ThrowKind::TypeError, &message);
        }
    };
    reject(rt, owner, ThrowKind::TypeError, message)
}

fn reject(
    rt: &mut Runtime,
    owner: Gc<Object>,
    kind: ThrowKind,
    message: &str,
) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, owner);
    let error = rt.new_error(kind, message)?;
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
