//! `ReadableStreamDefaultTee` (Streams §4.9.1,
//! <https://streams.spec.whatwg.org/#abstract-opdef-readablestreamdefaulttee>)
//! with `cloneForBranch2` false for `tee()`, true for the clone of a body
//! (Fetch "clone a body"): the variables of the algorithm are the
//! data of an internal object, the pull and cancel algorithms of the
//! branches are [`super::source::Source::Tee`], and the reads are
//! [`ReadRequest::Tee`]. The steps that go from one tee to the stream of
//! another nest under [`super::Nesting`].

use swb_js::{Gc, GenericData, Object, ReactionKind, Runtime, Tracer, Value, VmResult};

use super::default_controller as controller;
use super::default_reader::{self as reader, ReadRequest};
use super::readable_stream as rs;
use super::source::Source;
use super::{TeeStep, data_mut, nested, realm_of};
use crate::bindings as b;

/// The variables of `ReadableStreamDefaultTee`.
struct TeeState {
    /// The stream and its reader.
    stream: Gc<Object>,
    reader: Gc<Object>,
    reading: bool,
    read_again: bool,
    canceled: [bool; 2],
    reasons: [Value; 2],
    branches: [Option<Gc<Object>>; 2],
    cancel_promise: Gc<Object>,
    /// `cloneForBranch2`: the second branch gets a structured clone of each
    /// chunk.
    clone_for_branch2: bool,
    /// The chunk of the chunk steps until their microtask runs (one at a
    /// time: `reading` stays true until then).
    chunk: Value,
}

impl GenericData for TeeState {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.stream);
        tracer.object(self.reader);
        for reason in self.reasons {
            tracer.value(reason);
        }
        for branch in self.branches.iter().flatten() {
            tracer.object(*branch);
        }
        tracer.object(self.cancel_promise);
        tracer.value(self.chunk);
    }

    fn heap_size(&self) -> usize {
        112
    }
}

fn state(rt: &mut Runtime, tee: Gc<Object>) -> VmResult<&mut TeeState> {
    data_mut::<TeeState>(rt, tee)
}

/// `ReadableStreamDefaultTee(stream, cloneForBranch2)`: the two branches.
pub(crate) fn tee(
    rt: &mut Runtime,
    stream: Gc<Object>,
    clone_for_branch2: bool,
) -> b::Result<[Gc<Object>; 2]> {
    let realm = realm_of(rt, stream);
    let reader = reader::acquire(rt, realm, stream)?;
    let cancel_promise = rt.new_pending_promise(realm)?;
    let tee = super::new_internal(
        rt,
        realm,
        TeeState {
            stream,
            reader,
            reading: false,
            read_again: false,
            canceled: [false; 2],
            reasons: [Value::Undefined; 2],
            branches: [None; 2],
            cancel_promise,
            clone_for_branch2,
            chunk: Value::Undefined,
        },
    )?;
    let first = rs::create(rt, realm, Source::Tee { tee, second: false })?;
    state(rt, tee)?.branches[0] = Some(first);
    let second = rs::create(rt, realm, Source::Tee { tee, second: true })?;
    state(rt, tee)?.branches[1] = Some(second);
    let closed = reader::data(rt, reader)?.closed;
    rt.upon_settlement(closed, closed_settled, tee.into())?;
    Ok([first, second])
}

/// The branches' controllers that are not canceled.
fn live_controllers(rt: &mut Runtime, tee: Gc<Object>) -> VmResult<Vec<Gc<Object>>> {
    Ok(live_branches(rt, tee)?
        .into_iter()
        .map(|(_, c)| c)
        .collect())
}

/// The index and the controller of each branch that is not canceled.
fn live_branches(rt: &mut Runtime, tee: Gc<Object>) -> VmResult<Vec<(usize, Gc<Object>)>> {
    let tee_state = state(rt, tee)?;
    let (branches, canceled) = (tee_state.branches, tee_state.canceled);
    let mut controllers = Vec::new();
    for (index, (branch, canceled)) in branches.into_iter().zip(canceled).enumerate() {
        if let (Some(branch), false) = (branch, canceled) {
            controllers.push((index, rs::controller_of(rt, branch)?));
        }
    }
    Ok(controllers)
}

/// The pull algorithm of both branches.
pub(crate) fn pull(rt: &mut Runtime, tee: Gc<Object>) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, tee);
    let tee_state = state(rt, tee)?;
    if tee_state.reading {
        tee_state.read_again = true;
        return super::resolved_undefined(rt, realm);
    }
    tee_state.reading = true;
    nested(rt, TeeStep::Pull(tee), |rt| read(rt, tee))?;
    super::resolved_undefined(rt, realm)
}

/// The read of the tee's stream.
fn read(rt: &mut Runtime, tee: Gc<Object>) -> VmResult<()> {
    let r = state(rt, tee)?.reader;
    reader::read(rt, r, ReadRequest::Tee(tee))
}

/// The chunk steps: the rest runs in a microtask.
pub(crate) fn chunk_steps(rt: &mut Runtime, tee: Gc<Object>, chunk: Value) -> VmResult<()> {
    state(rt, tee)?.chunk = chunk;
    let realm = realm_of(rt, tee);
    super::queue_microtask(rt, realm, chunk_microtask, tee.into())
}

/// The microtask of the chunk steps: both branches get the chunk.
fn chunk_microtask(rt: &mut Runtime, data: Value, _: ReactionKind, _: Value) -> VmResult<Value> {
    let Value::Object(tee) = data else {
        return Ok(Value::Undefined);
    };
    let tee_state = state(rt, tee)?;
    tee_state.read_again = false;
    let chunk = std::mem::replace(&mut tee_state.chunk, Value::Undefined);
    let clone = tee_state.clone_for_branch2 && !tee_state.canceled[1];
    b::keep(rt, chunk);
    let chunk2 = if clone {
        let realm = realm_of(rt, tee);
        match crate::structured::clone_value(rt, realm, chunk) {
            Ok(copy) => copy,
            Err(exception) => {
                // "If cloneResult is an abrupt completion": both branches
                // error, the stream is canceled with the error, and
                // `cancelPromise` follows.
                let reason = controller::exception_value(rt, exception)?;
                b::keep(rt, reason);
                for branch in state(rt, tee)?.branches.into_iter().flatten() {
                    let controller = rs::controller_of(rt, branch)?;
                    controller::error(rt, controller, reason)?;
                }
                let (stream, promise) = {
                    let tee_state = state(rt, tee)?;
                    (tee_state.stream, tee_state.cancel_promise)
                };
                let result = rs::cancel(rt, stream, reason)?;
                super::follow(rt, promise, result)?;
                return Ok(Value::Undefined);
            }
        }
    } else {
        chunk
    };
    b::keep(rt, chunk2);
    for (index, controller) in live_branches(rt, tee)? {
        let chunk = if index == 1 { chunk2 } else { chunk };
        // The branches have the default size algorithm, which cannot throw;
        // a termination passes.
        if let Err(b::Exception::Js(error)) = controller::enqueue(rt, controller, chunk)
            && matches!(
                error,
                swb_js::VmError::Terminated(_) | swb_js::VmError::Internal(_)
            )
        {
            return Err(error);
        }
    }
    let tee_state = state(rt, tee)?;
    tee_state.reading = false;
    if tee_state.read_again {
        pull(rt, tee)?;
    }
    Ok(Value::Undefined)
}

/// The close steps of the tee's read request.
pub(crate) fn close_steps(rt: &mut Runtime, tee: Gc<Object>) -> VmResult<()> {
    nested(rt, TeeStep::Close(tee), |rt| close(rt, tee))
}

/// The body of the close steps.
fn close(rt: &mut Runtime, tee: Gc<Object>) -> VmResult<()> {
    state(rt, tee)?.reading = false;
    for controller in live_controllers(rt, tee)? {
        controller::close(rt, controller)?;
    }
    resolve_cancel_if_live(rt, tee)
}

/// "If canceled1 is false or canceled2 is false, resolve cancelPromise with
/// undefined."
fn resolve_cancel_if_live(rt: &mut Runtime, tee: Gc<Object>) -> VmResult<()> {
    let tee_state = state(rt, tee)?;
    if tee_state.canceled.contains(&false) {
        let promise = tee_state.cancel_promise;
        rt.resolve_pending_promise(promise, Value::Undefined)?;
    }
    Ok(())
}

/// The error steps of the tee's read request.
pub(crate) fn error_steps(rt: &mut Runtime, tee: Gc<Object>) -> VmResult<()> {
    state(rt, tee)?.reading = false;
    Ok(())
}

/// The cancel algorithm of a branch (`cancel1Algorithm`,
/// `cancel2Algorithm`).
pub(crate) fn cancel(
    rt: &mut Runtime,
    tee: Gc<Object>,
    second: bool,
    reason: Value,
) -> VmResult<Gc<Object>> {
    let index = usize::from(second);
    let tee_state = state(rt, tee)?;
    tee_state.canceled[index] = true;
    tee_state.reasons[index] = reason;
    let (both, promise) = (
        !tee_state.canceled.contains(&false),
        tee_state.cancel_promise,
    );
    if both {
        nested(rt, TeeStep::Cancel(tee), |rt| cancel_stream(rt, tee))?;
    }
    Ok(promise)
}

/// Cancels the tee's stream with the composite reason and resolves
/// `cancelPromise` with the result.
fn cancel_stream(rt: &mut Runtime, tee: Gc<Object>) -> VmResult<()> {
    let realm = realm_of(rt, tee);
    let tee_state = state(rt, tee)?;
    let (stream, reasons, promise) = (
        tee_state.stream,
        tee_state.reasons,
        tee_state.cancel_promise,
    );
    let composite = rt.new_array_of(realm, &reasons)?;
    let result = rs::cancel(rt, stream, composite.into())?;
    super::follow(rt, promise, result)
}

/// "Upon rejection of reader.[[closedPromise]]": both branches error.
fn closed_settled(
    rt: &mut Runtime,
    data: Value,
    kind: ReactionKind,
    reason: Value,
) -> VmResult<Value> {
    let (Value::Object(tee), ReactionKind::Reject) = (data, kind) else {
        return Ok(Value::Undefined);
    };
    let branches = state(rt, tee)?.branches;
    for branch in branches.into_iter().flatten() {
        let controller = rs::controller_of(rt, branch)?;
        controller::error(rt, controller, reason)?;
    }
    resolve_cancel_if_live(rt, tee)?;
    Ok(Value::Undefined)
}

/// Runs a step that waited ([`super::Nesting`]).
pub(super) fn run_deferred(rt: &mut Runtime, step: TeeStep) -> VmResult<()> {
    match step {
        TeeStep::Pull(tee) => read(rt, tee),
        TeeStep::Close(tee) => close(rt, tee),
        TeeStep::Cancel(tee) => cancel_stream(rt, tee),
    }
}
