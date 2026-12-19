//! `ReadableStreamPipeTo` (Streams §4.9.1,
//! <https://streams.spec.whatwg.org/#readable-stream-pipe-to>), and the
//! methods `pipeTo` and `pipeThrough`.
//!
//! The standard leaves the loop "in parallel" open; swb follows the order
//! of Chromium 148 (measured, `tools/probes/streams-writable.json`):
//!
//! - A read is a [`ReadRequest::Pipe`]; its chunk is written in a microtask
//!   after the chunk steps, as if the read had a promise. The next read
//!   follows at once while the destination's desired size is above 0;
//!   otherwise the pipe waits for the writer's `ready`.
//! - The source's errors and closing are seen through the reader's
//!   `closed` promise, one job after it settles, also when it settled
//!   before the pipe began. The destination's errors are seen through the
//!   writer's `closed`, and through its `ready` while the pipe waits for
//!   it (so an erroring destination counts as errored then). When the
//!   destination is not writable or is closing as the pipe begins, the
//!   four conditions apply at once, in the standard's order.
//! - The last write is followed by a promise one job later
//!   (`currentWrite`); a shutdown waits for it, one job more. Without a
//!   write it waits for nothing. A shutdown that begins while a chunk
//!   waits for its write takes one job more after the write, or after the
//!   writer's `ready` when the destination wants no more chunks.
//! - The promises of the abort of the destination and of its close are
//!   followed by a promise one job later; the promise of the cancel of the
//!   source is not.
//! - The abort algorithm of the signal goes on in a microtask. It waits for
//!   all of its actions, each followed by a promise one job later, as
//!   Web IDL's "wait for all" does; without actions, three jobs pass. So a
//!   chain of pipes whose signals are the signals of the destinations'
//!   controllers does not nest.
//!
//! The state of a pipe is the data of an internal object. The read request
//! of the source's reader, the reactions to the promises and the signal
//! hold it, so a pipe in progress lives as long as something can move it
//! on.

use swb_js::{Gc, GenericData, Object, ReactionKind, Runtime, Tracer, Value, VmResult};

use super::default_reader::{self as reader, ReadRequest};
use super::default_writer as writer;
use super::readable_stream::{self as rs, StreamState};
use super::writable_stream::{self as ws, WritableState};
use super::{data_mut, realm_of};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated::types::{ReadableWritablePair, StreamPipeOptions};

/// Chromium's message of the error of a pipe into a closed destination.
const DESTINATION_CLOSED: &str = "Destination stream closed";

/// What a shutdown does before it finalizes.
#[derive(Clone, Copy)]
enum Action {
    /// `WritableStreamAbort(dest, error)`.
    AbortDest(Value),
    /// `WritableStreamDefaultWriterCloseWithErrorPropagation(writer)`.
    CloseDest,
    /// `ReadableStreamCancel(source, error)`.
    CancelSource(Value),
    /// The actions of the abort algorithm of the signal with its reason.
    Signal(Value),
}

impl Action {
    fn trace(self, tracer: &mut Tracer<'_>) {
        match self {
            Action::AbortDest(value) | Action::CancelSource(value) | Action::Signal(value) => {
                tracer.value(value);
            }
            Action::CloseDest => {}
        }
    }
}

/// A shutdown that waits for the writes of the chunks that were read.
#[derive(Clone, Copy)]
struct Shutdown {
    action: Option<Action>,
    error: Option<Value>,
}

/// The variables of `ReadableStreamPipeTo`.
struct PipeState {
    source: Gc<Object>,
    dest: Gc<Object>,
    reader: Gc<Object>,
    writer: Gc<Object>,
    prevent_close: bool,
    prevent_abort: bool,
    prevent_cancel: bool,
    signal: Option<Gc<Object>>,
    /// The promise of `pipeTo`.
    promise: Gc<Object>,
    shutting_down: bool,
    /// A read request waits in the reader's list.
    reading: bool,
    /// A reaction to the writer's `ready` waits.
    waiting_ready: bool,
    /// The chunk of the chunk steps until their microtask writes it.
    chunk: Option<Value>,
    /// `currentWrite`: one job after the promise of the last write.
    current_write: Option<Gc<Object>>,
    /// The shutdown that waits for the writes. `finish_shutdown` takes it,
    /// so a chunk's microtask that runs later does not wait again.
    shutdown: Option<Shutdown>,
    /// The error of the finalization while the action of the shutdown
    /// runs.
    final_error: Option<Value>,
    /// The pipe finalized.
    finished: bool,
    /// The promises of the actions of a signal that are not settled yet,
    /// and the promise of all of them.
    remaining: u32,
    all: Option<Gc<Object>>,
    /// The abort algorithm of the signal waits for its microtask.
    aborting: bool,
}

impl GenericData for PipeState {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        let objects = [
            self.source,
            self.dest,
            self.reader,
            self.writer,
            self.promise,
        ];
        for object in objects {
            tracer.object(object);
        }
        for object in [self.signal, self.current_write, self.all]
            .into_iter()
            .flatten()
        {
            tracer.object(object);
        }
        if let Some(chunk) = self.chunk {
            tracer.value(chunk);
        }
        if let Some(shutdown) = &self.shutdown {
            if let Some(action) = shutdown.action {
                action.trace(tracer);
            }
            if let Some(error) = shutdown.error {
                tracer.value(error);
            }
        }
        if let Some(error) = self.final_error {
            tracer.value(error);
        }
    }

    fn heap_size(&self) -> usize {
        176
    }
}

/// The variables of the pipe `pipe`.
fn state(rt: &mut Runtime, pipe: Gc<Object>) -> VmResult<&mut PipeState> {
    data_mut::<PipeState>(rt, pipe)
}

/// The options of a pipe.
#[derive(Clone, Copy)]
struct Options {
    prevent_close: bool,
    prevent_abort: bool,
    prevent_cancel: bool,
    signal: Option<Gc<Object>>,
}

impl Options {
    fn of(options: &StreamPipeOptions) -> Options {
        Options {
            prevent_close: options.prevent_close,
            prevent_abort: options.prevent_abort,
            prevent_cancel: options.prevent_cancel,
            signal: options.signal.map(|signal| signal.object),
        }
    }
}

/// `ReadableStreamPipeTo(source, dest, ...)`: the promise of the pipe.
/// Neither stream may be locked.
fn pipe_to(
    rt: &mut Runtime,
    source: Gc<Object>,
    dest: Gc<Object>,
    options: Options,
) -> b::Result<Gc<Object>> {
    let realm = realm_of(rt, source);
    let reader = reader::acquire(rt, realm, source)?;
    b::keep(rt, reader.into());
    let writer = writer::acquire(rt, realm, dest)?;
    b::keep(rt, writer.into());
    rs::data(rt, source)?.disturbed = true;
    let promise = rt.new_pending_promise(realm)?;
    b::keep(rt, promise.into());
    let pipe = super::new_internal(
        rt,
        realm,
        PipeState {
            source,
            dest,
            reader,
            writer,
            prevent_close: options.prevent_close,
            prevent_abort: options.prevent_abort,
            prevent_cancel: options.prevent_cancel,
            signal: options.signal,
            promise,
            shutting_down: false,
            reading: false,
            waiting_ready: false,
            chunk: None,
            current_write: None,
            shutdown: None,
            final_error: None,
            finished: false,
            remaining: 0,
            all: None,
            aborting: false,
        },
    )?;
    b::keep(rt, pipe.into());
    if let Some(signal) = options.signal {
        if crate::abort::is_aborted(rt, signal)? {
            abort_algorithm(rt, pipe)?;
            return Ok(promise);
        }
        crate::abort::add_pipe(rt, signal, pipe)?;
    }
    let closed = reader::data(rt, reader)?.closed;
    rt.upon_settlement(closed, source_settled, pipe.into())?;
    let closed = writer::data(rt, writer)?.closed;
    rt.upon_settlement(closed, dest_settled, pipe.into())?;
    if start_conditions(rt, pipe)? {
        return Ok(promise);
    }
    step(rt, pipe)?;
    Ok(promise)
}

/// The conditions of the shutdown when the pipe begins: when the
/// destination is errored, erroring, closing or closed, Chromium applies
/// them at once in the standard's order (errors forward, errors backward,
/// closing forward, closing backward; measured, the web platform tests
/// `piping/multiple-propagation.any.js`); otherwise the promises tell the
/// pipe. True if the pipe shut down.
fn start_conditions(rt: &mut Runtime, pipe: Gc<Object>) -> VmResult<bool> {
    let pipe_state = state(rt, pipe)?;
    let (source, dest) = (pipe_state.source, pipe_state.dest);
    let (prevent_abort, prevent_close, prevent_cancel) = (
        pipe_state.prevent_abort,
        pipe_state.prevent_close,
        pipe_state.prevent_cancel,
    );
    let dest_state = ws::data(rt, dest)?.state;
    let closing = ws::close_queued_or_in_flight(rt, dest)?;
    if dest_state == WritableState::Writable && !closing {
        return Ok(false);
    }
    let source_data = rs::data(rt, source)?;
    let (source_state, source_error) = (source_data.state, source_data.stored_error);
    if source_state == StreamState::Errored {
        let action = (!prevent_abort).then_some(Action::AbortDest(source_error));
        shutdown(rt, pipe, action, Some(source_error))?;
        return Ok(true);
    }
    if dest_state == WritableState::Errored {
        errors_backward(rt, pipe)?;
        return Ok(true);
    }
    if source_state == StreamState::Closed {
        let action = (!prevent_close).then_some(Action::CloseDest);
        shutdown(rt, pipe, action, None)?;
        return Ok(true);
    }
    if closing || dest_state == WritableState::Closed {
        let error = super::type_error(rt, DESTINATION_CLOSED)?;
        let action = (!prevent_cancel).then_some(Action::CancelSource(error));
        shutdown(rt, pipe, action, Some(error))?;
        return Ok(true);
    }
    Ok(false)
}

/// The loop: read while the destination wants chunks, else wait for the
/// writer's `ready`.
fn step(rt: &mut Runtime, pipe: Gc<Object>) -> VmResult<()> {
    let pipe_state = state(rt, pipe)?;
    if pipe_state.shutting_down
        || pipe_state.reading
        || pipe_state.waiting_ready
        || pipe_state.chunk.is_some()
    {
        return Ok(());
    }
    let (reader, writer) = (pipe_state.reader, pipe_state.writer);
    match writer::get_desired_size(rt, writer)? {
        Some(size) if size > 0.0 => {
            state(rt, pipe)?.reading = true;
            reader::read(rt, reader, ReadRequest::Pipe(pipe))
        }
        // An errored destination: the writer's `closed` shuts down.
        None => Ok(()),
        Some(_) => {
            state(rt, pipe)?.waiting_ready = true;
            let ready = writer::data(rt, writer)?.ready;
            rt.upon_settlement(ready, ready_settled, pipe.into())
        }
    }
}

/// The writer's `ready` settled: read on, or (rejected) the destination
/// errors.
fn ready_settled(rt: &mut Runtime, data: Value, kind: ReactionKind, _: Value) -> VmResult<Value> {
    let Value::Object(pipe) = data else {
        return Ok(Value::Undefined);
    };
    let pipe_state = state(rt, pipe)?;
    pipe_state.waiting_ready = false;
    if pipe_state.shutting_down {
        return Ok(Value::Undefined);
    }
    match kind {
        ReactionKind::Fulfill => step(rt, pipe)?,
        ReactionKind::Reject => errors_backward(rt, pipe)?,
    }
    Ok(Value::Undefined)
}

/// The chunk steps of the pipe's read request: the write follows in a
/// microtask.
pub(crate) fn chunk_steps(rt: &mut Runtime, pipe: Gc<Object>, chunk: Value) -> VmResult<()> {
    let pipe_state = state(rt, pipe)?;
    pipe_state.reading = false;
    pipe_state.chunk = Some(chunk);
    let realm = realm_of(rt, pipe);
    super::queue_microtask(rt, realm, chunk_microtask, pipe.into())
}

/// The close and error steps of the pipe's read request: the reader's
/// `closed` tells the pipe what happened.
pub(crate) fn end_steps(rt: &mut Runtime, pipe: Gc<Object>) -> VmResult<()> {
    state(rt, pipe)?.reading = false;
    Ok(())
}

/// Writes the chunk that was read; then reads on, or goes on with the
/// shutdown that waited for it.
fn chunk_microtask(rt: &mut Runtime, data: Value, _: ReactionKind, _: Value) -> VmResult<Value> {
    let Value::Object(pipe) = data else {
        return Ok(Value::Undefined);
    };
    let pipe_state = state(rt, pipe)?;
    let Some(chunk) = pipe_state.chunk.take() else {
        return Ok(Value::Undefined);
    };
    let (dest, writer, shutting_down) =
        (pipe_state.dest, pipe_state.writer, pipe_state.shutting_down);
    b::keep(rt, chunk);
    // A shutdown writes the chunks that were read only into a destination
    // that is writable and not closing.
    let writable = ws::data(rt, dest)?.state == WritableState::Writable
        && !ws::close_queued_or_in_flight(rt, dest)?;
    let still_locked = writer::data(rt, writer)?.stream.is_some();
    if still_locked && (!shutting_down || writable) {
        let write = writer::write(rt, writer, chunk)?;
        rt.mark_promise_handled(write);
        let current = super::derived_settled(rt, write)?;
        state(rt, pipe)?.current_write = Some(current);
    }
    if state(rt, pipe)?.shutdown.is_none() {
        step(rt, pipe)?;
        return Ok(Value::Undefined);
    }
    // The shutdown began while the chunk waited: it goes on one job after
    // the write, or after the writer's `ready` when the destination wants
    // no more chunks (Chromium's order, measured).
    let realm = realm_of(rt, pipe);
    let locked = writer::data(rt, writer)?.stream.is_some();
    if locked && writer::get_desired_size(rt, writer)?.is_some_and(|size| size <= 0.0) {
        let ready = writer::data(rt, writer)?.ready;
        rt.upon_settlement(ready, ready_then_wait, pipe.into())?;
    } else {
        super::queue_microtask(rt, realm, wait_microtask, pipe.into())?;
    }
    Ok(Value::Undefined)
}

/// The writer's `ready` settled while a shutdown waits for the chunk that
/// was read before it: the wait for the writes follows one job later.
fn ready_then_wait(rt: &mut Runtime, data: Value, _: ReactionKind, _: Value) -> VmResult<Value> {
    if let Value::Object(pipe) = data {
        let realm = realm_of(rt, pipe);
        super::queue_microtask(rt, realm, wait_microtask, pipe.into())?;
    }
    Ok(Value::Undefined)
}

/// The microtask before a shutdown waits for the writes.
fn wait_microtask(rt: &mut Runtime, data: Value, _: ReactionKind, _: Value) -> VmResult<Value> {
    if let Value::Object(pipe) = data {
        wait_for_writes(rt, pipe)?;
    }
    Ok(Value::Undefined)
}

/// The reader's `closed` settled: the source closed or errored.
fn source_settled(rt: &mut Runtime, data: Value, kind: ReactionKind, _: Value) -> VmResult<Value> {
    let Value::Object(pipe) = data else {
        return Ok(Value::Undefined);
    };
    let pipe_state = state(rt, pipe)?;
    if pipe_state.shutting_down {
        return Ok(Value::Undefined);
    }
    let (source, prevent_abort, prevent_close) = (
        pipe_state.source,
        pipe_state.prevent_abort,
        pipe_state.prevent_close,
    );
    let source_state = rs::data(rt, source)?;
    match (kind, source_state.state) {
        // "Errors must be propagated forward".
        (ReactionKind::Reject, StreamState::Errored) => {
            let error = source_state.stored_error;
            let action = (!prevent_abort).then_some(Action::AbortDest(error));
            shutdown(rt, pipe, action, Some(error))?;
        }
        // "Closing must be propagated forward".
        (ReactionKind::Fulfill, _) => {
            let action = (!prevent_close).then_some(Action::CloseDest);
            shutdown(rt, pipe, action, None)?;
        }
        _ => {}
    }
    Ok(Value::Undefined)
}

/// The writer's `closed` settled: the destination errored; it closes only
/// by the pipe itself.
fn dest_settled(rt: &mut Runtime, data: Value, kind: ReactionKind, _: Value) -> VmResult<Value> {
    let Value::Object(pipe) = data else {
        return Ok(Value::Undefined);
    };
    if state(rt, pipe)?.shutting_down || kind == ReactionKind::Fulfill {
        return Ok(Value::Undefined);
    }
    errors_backward(rt, pipe)?;
    Ok(Value::Undefined)
}

/// "Errors must be propagated backward", if the destination is errored or
/// erroring.
fn errors_backward(rt: &mut Runtime, pipe: Gc<Object>) -> VmResult<()> {
    let pipe_state = state(rt, pipe)?;
    let (dest, prevent_cancel) = (pipe_state.dest, pipe_state.prevent_cancel);
    let dest_state = ws::data(rt, dest)?;
    if !matches!(
        dest_state.state,
        WritableState::Errored | WritableState::Erroring
    ) {
        return Ok(());
    }
    let error = dest_state.stored_error;
    let action = (!prevent_cancel).then_some(Action::CancelSource(error));
    shutdown(rt, pipe, action, Some(error))
}

/// "Shutdown with an action" (with `action`) or "shutdown" (without),
/// optionally with an error.
fn shutdown(
    rt: &mut Runtime,
    pipe: Gc<Object>,
    action: Option<Action>,
    error: Option<Value>,
) -> VmResult<()> {
    let pipe_state = state(rt, pipe)?;
    if pipe_state.shutting_down {
        return Ok(());
    }
    pipe_state.shutting_down = true;
    pipe_state.shutdown = Some(Shutdown { action, error });
    let (dest, chunk_waits) = (pipe_state.dest, pipe_state.chunk.is_some());
    let writable = ws::data(rt, dest)?.state == WritableState::Writable
        && !ws::close_queued_or_in_flight(rt, dest)?;
    if !writable {
        return finish_shutdown(rt, pipe);
    }
    // A chunk that was read and waits for its microtask is written first;
    // the microtask then waits for the writes.
    if chunk_waits {
        return Ok(());
    }
    wait_for_writes(rt, pipe)
}

/// "Wait until every chunk that has been read has been written": until the
/// last write settles (one job later), then the rest of the shutdown.
fn wait_for_writes(rt: &mut Runtime, pipe: Gc<Object>) -> VmResult<()> {
    match state(rt, pipe)?.current_write {
        None => finish_shutdown(rt, pipe),
        Some(current) => rt.upon_settlement(current, write_settled, pipe.into()),
    }
}

/// The last write settled: the shutdown goes on unless another write
/// followed it.
fn write_settled(rt: &mut Runtime, data: Value, _: ReactionKind, _: Value) -> VmResult<Value> {
    let Value::Object(pipe) = data else {
        return Ok(Value::Undefined);
    };
    let pipe_state = state(rt, pipe)?;
    let settled = pipe_state.current_write.is_some_and(|current| {
        matches!(
            rt.promise_settlement(current.into()),
            Some((
                swb_js::PromiseStatus::Fulfilled | swb_js::PromiseStatus::Rejected,
                _
            ))
        )
    });
    if settled {
        finish_shutdown(rt, pipe)?;
    } else {
        wait_for_writes(rt, pipe)?;
    }
    Ok(Value::Undefined)
}

/// The writes are done: perform the action, then finalize.
fn finish_shutdown(rt: &mut Runtime, pipe: Gc<Object>) -> VmResult<()> {
    let Some(Shutdown { action, error }) = state(rt, pipe)?.shutdown.take() else {
        return Ok(());
    };
    if let Some(error) = error {
        b::keep(rt, error);
    }
    let Some(action) = action else {
        return finalize(rt, pipe, error);
    };
    // The error of the finalization stays with the pipe until the action
    // settles. It is not a `shutdown` any more: a chunk's microtask that
    // runs before the action settles must not finalize (M22 step 5.2
    // review).
    state(rt, pipe)?.final_error = error;
    let promise = perform(rt, pipe, action)?;
    rt.upon_settlement(promise, action_settled, pipe.into())
}

/// Performs `action`: the promise that the pipe waits for.
fn perform(rt: &mut Runtime, pipe: Gc<Object>, action: Action) -> VmResult<Gc<Object>> {
    let pipe_state = state(rt, pipe)?;
    let (source, dest, writer) = (pipe_state.source, pipe_state.dest, pipe_state.writer);
    match action {
        Action::AbortDest(error) => {
            let promise = ws::abort(rt, dest, error)?;
            super::derived(rt, promise)
        }
        Action::CloseDest => {
            let promise = writer::close_with_error_propagation(rt, writer)?;
            super::derived(rt, promise)
        }
        Action::CancelSource(error) => rs::cancel(rt, source, error),
        Action::Signal(error) => perform_signal_actions(rt, pipe, error),
    }
}

/// The actions of the abort algorithm, and a promise that waits for all of
/// them (Web IDL "get a promise to wait for all": an empty list resolves
/// in a microtask, the first rejection rejects).
fn perform_signal_actions(
    rt: &mut Runtime,
    pipe: Gc<Object>,
    error: Value,
) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, pipe);
    let pipe_state = state(rt, pipe)?;
    let (source, dest) = (pipe_state.source, pipe_state.dest);
    let (prevent_abort, prevent_cancel) = (pipe_state.prevent_abort, pipe_state.prevent_cancel);
    let all = rt.new_pending_promise(realm)?;
    b::keep(rt, all.into());
    state(rt, pipe)?.all = Some(all);
    let mut parts = Vec::new();
    if !prevent_abort {
        let promise = if ws::data(rt, dest)?.state == WritableState::Writable {
            let promise = ws::abort(rt, dest, error)?;
            super::derived(rt, promise)?
        } else {
            super::resolved_undefined(rt, realm)?
        };
        b::keep(rt, promise.into());
        parts.push(promise);
    }
    if !prevent_cancel {
        let promise = if rs::data(rt, source)?.state == StreamState::Readable {
            let promise = rs::cancel(rt, source, error)?;
            super::derived(rt, promise)?
        } else {
            super::resolved_undefined(rt, realm)?
        };
        b::keep(rt, promise.into());
        parts.push(promise);
    }
    if parts.is_empty() {
        // Without actions, the promise of all of them settles two jobs
        // later (measured; Web IDL's microtask and one more).
        let empty = rt.new_pending_promise(realm)?;
        state(rt, pipe)?.all = Some(empty);
        super::queue_microtask(rt, realm, all_parts_fulfilled, pipe.into())?;
        return super::derived(rt, empty);
    }
    state(rt, pipe)?.remaining = u32::try_from(parts.len()).unwrap_or(u32::MAX);
    for part in parts {
        rt.upon_settlement(part, part_settled, pipe.into())?;
    }
    Ok(all)
}

/// One action of a signal settled.
fn part_settled(
    rt: &mut Runtime,
    data: Value,
    kind: ReactionKind,
    value: Value,
) -> VmResult<Value> {
    let Value::Object(pipe) = data else {
        return Ok(Value::Undefined);
    };
    let pipe_state = state(rt, pipe)?;
    let Some(all) = pipe_state.all else {
        return Ok(Value::Undefined);
    };
    match kind {
        ReactionKind::Reject => rt.reject_pending_promise(all, value)?,
        ReactionKind::Fulfill => {
            pipe_state.remaining = pipe_state.remaining.saturating_sub(1);
            if pipe_state.remaining == 0 {
                rt.resolve_pending_promise(all, Value::Undefined)?;
            }
        }
    }
    Ok(Value::Undefined)
}

/// The microtask of a signal without actions.
fn all_parts_fulfilled(
    rt: &mut Runtime,
    data: Value,
    _: ReactionKind,
    _: Value,
) -> VmResult<Value> {
    if let Value::Object(pipe) = data
        && let Some(all) = state(rt, pipe)?.all
    {
        rt.resolve_pending_promise(all, Value::Undefined)?;
    }
    Ok(Value::Undefined)
}

/// The promise of the action settled: finalize with the original error, or
/// with the action's.
fn action_settled(
    rt: &mut Runtime,
    data: Value,
    kind: ReactionKind,
    value: Value,
) -> VmResult<Value> {
    let Value::Object(pipe) = data else {
        return Ok(Value::Undefined);
    };
    let original = state(rt, pipe)?.final_error.take();
    let error = match kind {
        ReactionKind::Fulfill => original,
        ReactionKind::Reject => Some(value),
    };
    // Only the pipe held the error: `finalize` allocates before it uses it.
    if let Some(error) = error {
        b::keep(rt, error);
    }
    finalize(rt, pipe, error)?;
    Ok(Value::Undefined)
}

/// "Finalize": release the writer and the reader, forget the signal, and
/// settle the pipe's promise.
fn finalize(rt: &mut Runtime, pipe: Gc<Object>, error: Option<Value>) -> VmResult<()> {
    let pipe_state = state(rt, pipe)?;
    if pipe_state.finished {
        return Ok(());
    }
    pipe_state.finished = true;
    let (writer, reader, signal, promise) = (
        pipe_state.writer,
        pipe_state.reader,
        pipe_state.signal,
        pipe_state.promise,
    );
    writer::release(rt, writer)?;
    if reader::data(rt, reader)?.stream.is_some() {
        reader::release(rt, reader)?;
    }
    if let Some(signal) = signal {
        crate::abort::remove_pipe(rt, signal, pipe);
    }
    match error {
        Some(error) => rt.reject_pending_promise(promise, error),
        None => rt.resolve_pending_promise(promise, Value::Undefined),
    }
}

/// The abort algorithm of the signal (`ReadableStreamPipeTo` step 14):
/// shut down with the actions of the signal and its reason, in a microtask
/// (Chromium's order, measured).
pub(crate) fn abort_algorithm(rt: &mut Runtime, pipe: Gc<Object>) -> VmResult<()> {
    let pipe_state = state(rt, pipe)?;
    if pipe_state.aborting || pipe_state.shutting_down {
        return Ok(());
    }
    pipe_state.aborting = true;
    let realm = realm_of(rt, pipe);
    super::queue_microtask(rt, realm, abort_microtask, pipe.into())
}

/// The microtask of the abort algorithm.
fn abort_microtask(rt: &mut Runtime, data: Value, _: ReactionKind, _: Value) -> VmResult<Value> {
    let Value::Object(pipe) = data else {
        return Ok(Value::Undefined);
    };
    let Some(signal) = state(rt, pipe)?.signal else {
        return Ok(Value::Undefined);
    };
    let error = crate::abort::reason_of(rt, signal)?;
    b::keep(rt, error);
    shutdown(rt, pipe, Some(Action::Signal(error)), Some(error))?;
    Ok(Value::Undefined)
}

/// `pipeTo` and `pipeThrough` of `ReadableStream` (§4.2.4).
pub(crate) fn pipe_to_method(
    cx: &mut Cx<'_>,
    this: Platform,
    destination: Platform,
    options: &StreamPipeOptions,
) -> b::Result<Gc<Object>> {
    if rs::is_locked(cx.rt, this.object)? {
        return Err(Exception::type_error("Cannot pipe a locked stream"));
    }
    if ws::is_locked(cx.rt, destination.object)? {
        return Err(Exception::type_error("Cannot pipe to a locked stream"));
    }
    pipe_to(cx.rt, this.object, destination.object, Options::of(options))
}

/// `pipeThrough(transform, options)`.
pub(crate) fn pipe_through_method(
    cx: &mut Cx<'_>,
    this: Platform,
    transform: &ReadableWritablePair,
    options: &StreamPipeOptions,
) -> b::Result<Gc<Object>> {
    if rs::is_locked(cx.rt, this.object)? {
        return Err(Exception::type_error("Cannot pipe a locked stream"));
    }
    if ws::is_locked(cx.rt, transform.writable.object)? {
        return Err(Exception::type_error("parameter 1's 'writable' is locked"));
    }
    let promise = pipe_to(
        cx.rt,
        this.object,
        transform.writable.object,
        Options::of(options),
    )?;
    cx.rt.mark_promise_handled(promise);
    Ok(transform.readable.object)
}
