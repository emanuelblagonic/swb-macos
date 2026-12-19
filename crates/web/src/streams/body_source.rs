//! The native sources of a body that is complete when its stream is made
//! (Fetch §5.1 "Body mixin", File API "`stream()`"; ADR 0058 section 4): the
//! bytes of a `Request`, a `Response` or a `Blob`. A stream of these has the
//! high water mark 0, so a chunk is made only when a read asks for it; a
//! body that nobody reads costs the stream object and nothing else.
//!
//! A body that comes from bytes or a string is one chunk (as in Chromium); a
//! body that comes from a `Blob` is delivered in chunks of 64 KiB
//! ([`CHUNK_SIZE`]; Chromium's sizes vary from run to run, measured in
//! `tools/probes/streams-bodies.json`).

use std::sync::Arc;

use swb_js::{Gc, Object, Runtime, Value, VmResult};

use super::default_controller::{self as controller, Start};
use super::readable_stream as rs;
use super::source::Source;
use crate::bindings as b;
use crate::file_api::BlobBytes;

/// The size of the chunks of a Blob's stream.
pub(crate) const CHUNK_SIZE: usize = 64 << 10;

/// Where the chunks of a native stream come from.
pub(crate) enum Bytes {
    /// A shared vector, in chunks of `chunk` bytes.
    Vector {
        data: Arc<Vec<u8>>,
        offset: usize,
        chunk: usize,
    },
    /// The pieces of a `Blob`, in chunks of [`CHUNK_SIZE`].
    Blob { bytes: BlobBytes, offset: u64 },
}

impl Bytes {
    /// The bytes that the source keeps alive (charged to the heap with the
    /// controller).
    pub(crate) fn heap_size(&self) -> usize {
        match self {
            Bytes::Vector { data, .. } => data.capacity(),
            Bytes::Blob { bytes, .. } => usize::try_from(bytes.backing_len()).unwrap_or(usize::MAX),
        }
    }

    /// The next chunk, and whether it is the last (`None` for an empty
    /// body).
    fn next(&mut self) -> Option<(Vec<u8>, bool)> {
        match self {
            Bytes::Vector {
                data,
                offset,
                chunk,
            } => {
                let end = offset.saturating_add(*chunk).min(data.len());
                if *offset >= end {
                    return None;
                }
                let bytes = data.get(*offset..end).unwrap_or(&[]).to_vec();
                *offset = end;
                Some((bytes, end >= data.len()))
            }
            Bytes::Blob { bytes, offset } => {
                let len = bytes.len();
                let end = offset.saturating_add(CHUNK_SIZE as u64).min(len);
                if *offset >= end {
                    return None;
                }
                let chunk = bytes.copy_range(*offset, end);
                *offset = end;
                Some((chunk, end >= len))
            }
        }
    }
}

/// A new readable stream of `realm` over a shared vector: one chunk, or
/// chunks of [`CHUNK_SIZE`] when `chunked`.
pub(crate) fn vector_stream(
    rt: &mut Runtime,
    realm: u32,
    data: Arc<Vec<u8>>,
    chunked: bool,
) -> b::Result<Gc<Object>> {
    let chunk = if chunked { CHUNK_SIZE } else { usize::MAX };
    let source = Source::Bytes(Bytes::Vector {
        data,
        offset: 0,
        chunk,
    });
    rs::create_with(rt, realm, Start::None, source, 0.0, None)
}

/// A new readable stream of `realm` over the bytes of a `Blob`
/// (`Blob.stream()`).
pub(crate) fn blob_stream(rt: &mut Runtime, realm: u32, bytes: BlobBytes) -> b::Result<Gc<Object>> {
    let source = Source::Bytes(Bytes::Blob { bytes, offset: 0 });
    rs::create_with(rt, realm, Start::None, source, 0.0, None)
}

/// A new `Uint8Array` of `realm` with `bytes`.
pub(crate) fn uint8_array(rt: &mut Runtime, realm: u32, bytes: Vec<u8>) -> VmResult<Value> {
    let length = bytes.len();
    let buffer = rt.create_array_buffer(realm, bytes, None)?;
    Ok(rt
        .create_view(realm, Some("Uint8"), buffer, 0, Some(length))?
        .into())
}

/// The pull algorithm of a native source: the next chunk, and `close()`
/// after the last one (an empty body closes without a chunk).
pub(crate) fn pull(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<Gc<Object>> {
    let realm = super::realm_of(rt, controller);
    let next = match &mut controller::data(rt, controller)?.source {
        Source::Bytes(bytes) => bytes.next(),
        _ => None,
    };
    match next {
        Some((bytes, last)) => {
            let chunk = uint8_array(rt, realm, bytes)?;
            controller::enqueue(rt, controller, chunk).map_err(b::Exception::into_vm_error)?;
            if last {
                controller::close(rt, controller)?;
            }
        }
        None => controller::close(rt, controller)?,
    }
    super::resolved_undefined(rt, realm)
}
