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
//!
//! The body of a `fetch()` response arrives in parts (M22 step 6,
//! [`NetSource`]): a pull gives what is there as one chunk of at most 2 MiB.
//! A pull that finds nothing returns a pending promise and waits in the
//! table of the runtime's bodies (`fetch/network.rs`) until the task of the
//! next part ([`network_ready`]). The end closes the stream, a failure
//! errors it with `TypeError: network error`, and an abort with an
//! `AbortError`.

use std::sync::Arc;

use swb_js::{Gc, Object, Runtime, ThrowKind, Tracer, Value, VmResult};
use swb_net::BodyEnd;

use super::default_controller::{self as controller, Start};
use super::readable_stream as rs;
use super::source::Source;
use crate::bindings as b;
use crate::fetch::network::{self, MAX_CHUNK, NetBody, Waiter};
use crate::file_api::BlobBytes;

/// The source of the stream of a `fetch()` body that arrives in parts.
#[derive(Debug)]
pub(crate) struct NetSource {
    body: NetBody,
    /// The promise of a pull that waits for a part.
    pending: Option<Gc<Object>>,
}

impl NetSource {
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(pending) = self.pending {
            tracer.object(pending);
        }
    }
}

/// A new readable stream of `realm` over a body that arrives in parts; the
/// body goes to stream mode (its thread waits when the page does not read).
pub(crate) fn network_stream(rt: &mut Runtime, realm: u32, body: NetBody) -> b::Result<Gc<Object>> {
    body.incoming().want_stream();
    let source = Source::Network(NetSource {
        body,
        pending: None,
    });
    rs::create_with(rt, realm, Start::None, source, 0.0, None)
}

/// The pull of a body from the network: a chunk, the close or the error at
/// once if they are there, else a promise that the task of the next part
/// resolves.
pub(crate) fn network_pull(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<Gc<Object>> {
    let realm = super::realm_of(rt, controller);
    if fill(rt, controller)? {
        return super::resolved_undefined(rt, realm);
    }
    let promise = rt.new_pending_promise(realm)?;
    let tag = match &mut controller::data(rt, controller)?.source {
        Source::Network(source) => {
            source.pending = Some(promise);
            source.body.tag()
        }
        _ => return Ok(promise),
    };
    if !network::wait(rt, tag, Waiter::Pull(controller))? {
        // The body left the table: it is done, so the next look answers.
        network_ready(rt, controller)?;
    }
    Ok(promise)
}

/// The task of the next part: a pull that waits gets its answer, or waits
/// on.
pub(crate) fn network_ready(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<()> {
    let tag = match &controller::data(rt, controller)?.source {
        Source::Network(source) => source.body.tag(),
        // Cancelled or errored meanwhile.
        _ => return Ok(()),
    };
    if !fill(rt, controller)? {
        network::wait(rt, tag, Waiter::Pull(controller))?;
        return Ok(());
    }
    let pending = match &mut controller::data(rt, controller)?.source {
        Source::Network(source) => source.pending.take(),
        _ => None,
    };
    if let Some(promise) = pending {
        b::keep(rt, promise.into());
        rt.resolve_pending_promise(promise, Value::Undefined)?;
    }
    Ok(())
}

/// Gives the stream of `controller` what its body has: true if it had
/// something (bytes, the end, a failure, an abort), false if the pull must
/// wait.
fn fill(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<bool> {
    let realm = super::realm_of(rt, controller);
    let (taken, cancelled, body) = match &controller::data(rt, controller)?.source {
        Source::Network(source) => (
            source.body.take(MAX_CHUNK),
            source.body.incoming().is_cancelled(),
            (source.body.tag(), Arc::clone(source.body.incoming())),
        ),
        _ => return Ok(true),
    };
    if taken.end == Some(BodyEnd::Complete) {
        // The page reads the end: the body owes its resource entry now.
        network::read_to_end(rt, body.0, &body.1)?;
    }
    if !taken.bytes.is_empty() {
        let chunk = uint8_array(rt, realm, taken.bytes)?;
        controller::enqueue(rt, controller, chunk).map_err(b::Exception::into_vm_error)?;
        // A failure after these bytes errors the stream at the next pull, so
        // that the page gets them first.
        if taken.end == Some(BodyEnd::Complete) {
            controller::close(rt, controller)?;
        }
        return Ok(true);
    }
    match taken.end {
        Some(BodyEnd::Complete) => controller::close(rt, controller)?,
        Some(end @ BodyEnd::Failed(_)) => {
            network::log_end(&end);
            let error = rt.new_error(ThrowKind::TypeError, network::NETWORK_ERROR)?;
            controller::error(rt, controller, error.into())?;
        }
        // Only an abort cancels a body that still has a reader.
        None if cancelled => {
            let error = crate::fetch::body::body_stream_aborted_error(rt, realm)
                .map_err(b::Exception::into_vm_error)?;
            controller::error(rt, controller, error)?;
        }
        None => return Ok(false),
    }
    Ok(true)
}

/// The size of the chunks of a Blob's stream.
const CHUNK_SIZE: usize = 64 << 10;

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
