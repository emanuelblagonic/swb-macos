//! The read of a whole body (Fetch §5.1 "consume body",
//! <https://fetch.spec.whatwg.org/#concept-body-consume-body>) for `text()`,
//! `json()`, `arrayBuffer()`, `bytes()`, `blob()` and `formData()`.
//!
//! A read is an internal object ([`Consume`]) that the promise's settlement
//! waits for. Two kinds:
//!
//! - **Bytes** ([`start_bytes`]): the body has no stream; the bytes are
//!   taken. The promise settles in a task ([`Task::BodyRead`]), as in
//!   Chromium (probe cases `order-late` and `order-early`: after the
//!   microtasks, before a message or timer that the page queued
//!   afterwards).
//! - **Stream** ([`start_stream`]): the body has a stream. A reader of it
//!   reads until the end with [`ReadRequest::Collect`]: no promise that a page
//!   can see, no lookup of `then`. A chunk must be a `Uint8Array`; a chunk
//!   of another kind, or an error of the stream, rejects with `TypeError:
//!   Failed to fetch` whatever the stream's own error is (Chromium), one
//!   microtask later. At the end the promise settles two tasks later. The
//!   reader is never released: the stream stays locked and disturbed
//!   (Chromium).
//!
//! - **Network** ([`start_network`], M22 step 6): the body of a `fetch()`
//!   response that arrives in parts and has no stream. The read takes the
//!   reader of the body (it owns it: `(await fetch(url)).text()` keeps no
//!   `Response`) and waits for the end in the table of the runtime's bodies
//!   (`network.rs`), which keeps it alive; the parts wait in the body, in
//!   the document's budget, so an endless body fails there. At the end it
//!   takes the bytes, and the promise settles in the next task; a failure
//!   rejects with `TypeError: Failed to fetch`, an abort with its
//!   `AbortError`, one microtask later.
//!
//! The reads of the chunks of a queue go in a loop, not by recursion: a
//! chunk that arrives while the loop runs only sets a flag. The collected
//! bytes count against the heap before they grow, so a page's endless
//! stream ends at the heap limit.
//!
//! The object of a read waits in the table of the document (`reads`) from
//! the end of the data until its task, so a page that dropped the response
//! still gets its answer.

use std::borrow::Cow;
use std::sync::Arc;

use swb_js::{
    Gc, GenericData, Object, ReactionKind, Runtime, Slots, ThrowKind, Tracer, Value, VmResult,
};

use super::body::{self, Read};
use super::network::{self, MAX_CHUNK, NetBody, Waiter};
use crate::bindings as b;
use crate::event_loop::Task;
use crate::state::state_mut;
use crate::streams::default_reader::{self as reader, ReadRequest};
use crate::streams::{data_mut, new_internal, queue_microtask};

/// The tasks between the end of a stream and its promise's settlement.
const STREAM_TASKS: u8 = 2;

/// The variables of one read.
struct Consume {
    promise: Gc<Object>,
    headers: Gc<Object>,
    realm: u32,
    what: Read,
    /// The interface that names the `SyntaxError` of `json()` (bodies
    /// without a stream, `body::convert`).
    context: Option<&'static str>,
    /// The bytes of a body without a stream, until the task.
    shared: Option<Arc<Vec<u8>>>,
    /// The reader of a body with a stream.
    reader: Option<Gc<Object>>,
    /// The bytes collected so far.
    collected: Vec<u8>,
    /// The loop of reads runs.
    running: bool,
    /// A chunk arrived while the loop ran.
    got: bool,
    /// The read ended: its promise settles (or will).
    finished: bool,
    /// The tasks that remain before the promise settles.
    tasks: u8,
    /// The reader of a body from the network, until its end.
    net: Option<NetBody>,
    /// The value that rejects the promise instead of `TypeError: Failed to
    /// fetch` (the `AbortError` of an abort).
    error: Option<Value>,
}

impl GenericData for Consume {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.promise);
        tracer.object(self.headers);
        if let Some(reader) = self.reader {
            tracer.object(reader);
        }
        if let Some(error) = self.error {
            tracer.value(error);
        }
    }

    fn heap_size(&self) -> usize {
        let network = if self.net.is_some() {
            network::BODY_COST
        } else {
            0
        };
        96 + network + self.collected.capacity() + self.shared.as_ref().map_or(0, |d| d.capacity())
    }
}

fn state(rt: &mut Runtime, read: Gc<Object>) -> VmResult<&mut Consume> {
    data_mut::<Consume>(rt, read)
}

/// A new read with its promise.
fn new_read(
    rt: &mut Runtime,
    realm: u32,
    headers: Gc<Object>,
    what: Read,
) -> VmResult<(Gc<Object>, Gc<Object>)> {
    let promise = rt.new_pending_promise(realm)?;
    b::keep(rt, promise.into());
    let read = new_internal(
        rt,
        realm,
        Consume {
            promise,
            headers,
            realm,
            what,
            context: None,
            shared: None,
            reader: None,
            collected: Vec::new(),
            running: false,
            got: false,
            finished: false,
            tasks: 0,
            net: None,
            error: None,
        },
    )?;
    b::keep(rt, read.into());
    Ok((promise, read))
}

/// A read of the bytes of a body that has no stream: the promise settles
/// in the next task.
pub(crate) fn start_bytes(
    rt: &mut Runtime,
    realm: u32,
    headers: Gc<Object>,
    what: Read,
    data: Arc<Vec<u8>>,
    slow: bool,
    context: Option<&'static str>,
) -> VmResult<Gc<Object>> {
    let (promise, read) = new_read(rt, realm, headers, what)?;
    let consume = state(rt, read)?;
    consume.shared = Some(data);
    consume.context = context;
    // A body that Chromium reads through streams (a Blob, a clone) takes
    // two tasks (measured).
    schedule(rt, read, if slow { STREAM_TASKS } else { 1 })?;
    Ok(promise)
}

/// A read of `stream` to its end. The stream is not locked and not
/// disturbed.
pub(crate) fn start_stream(
    rt: &mut Runtime,
    realm: u32,
    headers: Gc<Object>,
    what: Read,
    stream: Gc<Object>,
) -> b::Result<Gc<Object>> {
    let reader = reader::acquire(rt, realm, stream)?;
    b::keep(rt, reader.into());
    let (promise, read) = new_read(rt, realm, headers, what)?;
    state(rt, read)?.reader = Some(reader);
    collect(rt, read)?;
    Ok(promise)
}

/// A read of the body from the network `body` (no stream) to its end.
pub(crate) fn start_network(
    rt: &mut Runtime,
    realm: u32,
    headers: Gc<Object>,
    what: Read,
    body: NetBody,
    context: Option<&'static str>,
) -> VmResult<Gc<Object>> {
    let (promise, read) = new_read(rt, realm, headers, what)?;
    let consume = state(rt, read)?;
    consume.net = Some(body);
    consume.context = context;
    drain(rt, read)?;
    Ok(promise)
}

/// The task of the next part of the body of a network read.
pub(crate) fn network_ready(rt: &mut Runtime, read: Gc<Object>) -> VmResult<()> {
    drain(rt, read)
}

/// Ends a network read when its body has ended (takes the bytes), or
/// waits for the next part.
fn drain(rt: &mut Runtime, read: Gc<Object>) -> VmResult<()> {
    let consume = state(rt, read)?;
    if consume.finished {
        return Ok(());
    }
    let Some(body) = &consume.net else {
        return Ok(());
    };
    let (end, cancelled, tag) = (
        body.incoming().end(),
        body.incoming().is_cancelled(),
        body.tag(),
    );
    match end {
        Some(swb_net::BodyEnd::Complete) => take_all(rt, read),
        Some(end @ swb_net::BodyEnd::Failed(_)) => {
            network::log_end(&end);
            state(rt, read)?.net = None;
            fail(rt, read)
        }
        // Only an abort cancels a body that still has a reader; the abort
        // steps reject the read.
        None if cancelled => {
            state(rt, read)?.net = None;
            fail(rt, read)
        }
        None => {
            if network::wait(rt, tag, Waiter::Read(read))? {
                return Ok(());
            }
            // Not in the table, so done: cannot happen without an end.
            state(rt, read)?.net = None;
            fail(rt, read)
        }
    }
}

/// Takes the bytes of a network body that ended, and settles in a task.
fn take_all(rt: &mut Runtime, read: Gc<Object>) -> VmResult<()> {
    let total = state(rt, read)?.net.as_ref().map_or(0, NetBody::available);
    // One charge for the whole body.
    if let Err(error) = grow(rt, read, usize::try_from(total).unwrap_or(usize::MAX)) {
        let consume = state(rt, read)?;
        consume.finished = true;
        consume.net = None;
        return Err(error);
    }
    let mut rounds = 0u32;
    loop {
        let consume = state(rt, read)?;
        let Some(body) = &consume.net else {
            return Ok(());
        };
        let taken = body.take(MAX_CHUNK);
        if !taken.bytes.is_empty() {
            if let Err(error) = grow(rt, read, taken.bytes.len()) {
                // The heap limit: the read ends, and so does the download.
                let consume = state(rt, read)?;
                consume.finished = true;
                consume.net = None;
                consume.collected = Vec::new();
                return Err(error);
            }
            state(rt, read)?.collected.extend_from_slice(&taken.bytes);
        }
        match taken.end {
            Some(swb_net::BodyEnd::Complete) => {
                let consume = state(rt, read)?;
                consume.finished = true;
                consume.net = None;
                return schedule(rt, read, 1);
            }
            Some(end @ swb_net::BodyEnd::Failed(_)) => {
                network::log_end(&end);
                state(rt, read)?.net = None;
                return fail(rt, read);
            }
            None if !taken.bytes.is_empty() => {}
            // Cannot happen: the body ended.
            None => {
                state(rt, read)?.net = None;
                return fail(rt, read);
            }
        }
        rounds += 1;
        if rounds.is_multiple_of(64) {
            rt.check_time()?;
        }
    }
}

/// The fetch of a network read was aborted: the promise rejects with
/// `error` one microtask later, and the download stops.
pub(crate) fn abort(rt: &mut Runtime, read: Gc<Object>, error: Value) -> VmResult<()> {
    let consume = state(rt, read)?;
    if consume.finished {
        return Ok(());
    }
    consume.error = Some(error);
    consume.net = None;
    fail(rt, read)
}

/// The loop of reads: reads while a chunk comes at once; stops when a read
/// waits, or the read ended.
fn collect(rt: &mut Runtime, read: Gc<Object>) -> VmResult<()> {
    state(rt, read)?.running = true;
    let mut rounds = 0u32;
    let result = loop {
        let consume = state(rt, read)?;
        if consume.finished {
            break Ok(());
        }
        consume.got = false;
        let Some(reader) = consume.reader else {
            break Ok(());
        };
        if reader::data(rt, reader)?.stream.is_none() {
            // A released reader cannot read: the body failed.
            fail(rt, read)?;
            break Ok(());
        }
        rounds += 1;
        if rounds.is_multiple_of(1024)
            && let Err(error) = rt.check_time()
        {
            break Err(error);
        }
        if let Err(error) = reader::read(rt, reader, ReadRequest::Collect(read)) {
            break Err(error);
        }
        let consume = state(rt, read)?;
        if !consume.got || consume.finished {
            break Ok(());
        }
    };
    state(rt, read)?.running = false;
    result
}

/// The chunk steps of the read request of [`collect`].
pub(crate) fn chunk_steps(rt: &mut Runtime, read: Gc<Object>, chunk: Value) -> VmResult<()> {
    if state(rt, read)?.finished {
        return Ok(());
    }
    // Fetch "consume body": a chunk that is not a `Uint8Array` is an error.
    // So is one whose buffer is detached (Chromium 148 rejects; measured in
    // the review of M22 step 5.3).
    let bytes = match chunk {
        Value::Object(object) => match rt.slots_of(object)? {
            Slots::View {
                element: Some("Uint8"),
                buffer,
                ..
            } if !matches!(
                rt.slots_of(buffer)?,
                Slots::ArrayBuffer { detached: true, .. }
            ) =>
            {
                crate::file_api::buffer_bytes(rt, object).map_err(b::Exception::into_vm_error)?
            }
            _ => None,
        },
        _ => None,
    };
    let Some(bytes) = bytes else {
        return fail(rt, read);
    };
    grow(rt, read, bytes.len())?;
    let consume = state(rt, read)?;
    consume.collected.extend_from_slice(&bytes);
    if consume.running {
        consume.got = true;
        return Ok(());
    }
    collect(rt, read)
}

/// Makes room for `more` bytes, charging the growth to the heap first.
fn grow(rt: &mut Runtime, read: Gc<Object>, more: usize) -> VmResult<()> {
    let consume = state(rt, read)?;
    let (len, capacity) = (consume.collected.len(), consume.collected.capacity());
    let needed = len.saturating_add(more);
    if needed <= capacity {
        return Ok(());
    }
    let new_capacity = needed.max(capacity.saturating_mul(2));
    // The charge can collect: the read is kept by the open scope and its
    // reader's list.
    b::keep(rt, read.into());
    rt.charge_host_growth(new_capacity - capacity)?;
    let consume = state(rt, read)?;
    let more = new_capacity - consume.collected.len();
    consume.collected.reserve_exact(more);
    Ok(())
}

/// The close steps: the whole body is here.
pub(crate) fn close_steps(rt: &mut Runtime, read: Gc<Object>) -> VmResult<()> {
    let consume = state(rt, read)?;
    if consume.finished {
        return Ok(());
    }
    consume.finished = true;
    schedule(rt, read, STREAM_TASKS)
}

/// The error steps: the promise rejects with `TypeError: Failed to fetch`
/// one microtask later.
pub(crate) fn error_steps(rt: &mut Runtime, read: Gc<Object>) -> VmResult<()> {
    fail(rt, read)
}

fn fail(rt: &mut Runtime, read: Gc<Object>) -> VmResult<()> {
    let consume = state(rt, read)?;
    if consume.finished {
        return Ok(());
    }
    consume.finished = true;
    consume.collected = Vec::new();
    let realm = consume.realm;
    queue_microtask(rt, realm, reject, read.into())
}

/// The microtask of a failed read.
fn reject(rt: &mut Runtime, data: Value, _: ReactionKind, _: Value) -> VmResult<Value> {
    let Value::Object(read) = data else {
        return Ok(Value::Undefined);
    };
    let consume = state(rt, read)?;
    let (promise, error) = (consume.promise, consume.error.take());
    let error = match error {
        Some(error) => error,
        None => rt
            .new_error(ThrowKind::TypeError, "Failed to fetch")?
            .into(),
    };
    rt.reject_pending_promise(promise, error)?;
    Ok(Value::Undefined)
}

/// Queues the first of `tasks` tasks that end in the settlement of the
/// promise of `read`; the table of the document keeps the read meanwhile.
fn schedule(rt: &mut Runtime, read: Gc<Object>, tasks: u8) -> VmResult<()> {
    state(rt, read)?.tasks = tasks;
    let app = state_mut(rt)?;
    app.doc.fetches.next_read += 1;
    let id = app.doc.fetches.next_read;
    app.doc.fetches.reads.insert(id, read);
    let due = app.doc.clock.page_now();
    app.event_loop.tasks.push(due, Task::BodyRead(id));
    Ok(())
}

/// A task of a read (`Task::BodyRead`): the next one, or the settlement.
pub(crate) fn run_task(rt: &mut Runtime, id: u64) -> VmResult<()> {
    let app = state_mut(rt)?;
    let Some(read) = app.doc.fetches.reads.get(&id).copied() else {
        return Ok(());
    };
    let consume = state(rt, read)?;
    consume.tasks = consume.tasks.saturating_sub(1);
    if consume.tasks > 0 {
        let app = state_mut(rt)?;
        let due = app.doc.clock.page_now();
        app.event_loop.tasks.push(due, Task::BodyRead(id));
        return Ok(());
    }
    // Out of the table, the read lives as long as this task's scope.
    rt.heap_mut().record(read);
    state_mut(rt)?.doc.fetches.reads.remove(&id);
    settle(rt, read)
}

/// Settles the promise with the conversion of the bytes.
fn settle(rt: &mut Runtime, read: Gc<Object>) -> VmResult<()> {
    let consume = state(rt, read)?;
    let (promise, headers, realm, what, context) = (
        consume.promise,
        consume.headers,
        consume.realm,
        consume.what,
        consume.context,
    );
    let shared = consume.shared.take();
    let collected = std::mem::take(&mut consume.collected);
    let bytes = match &shared {
        Some(data) => Cow::Borrowed(data.as_slice()),
        None => Cow::Owned(collected),
    };
    let converted = body::convert(rt, realm, headers, what, bytes, context)
        .map_err(b::Exception::into_vm_error)?;
    match converted {
        Ok(value) => {
            b::keep(rt, value);
            rt.resolve_pending_promise(promise, value)
        }
        Err(reason) => {
            b::keep(rt, reason);
            rt.reject_pending_promise(promise, reason)
        }
    }
}
