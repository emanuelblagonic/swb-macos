//! `AbortController` and `AbortSignal` (DOM §3.1,
//! <https://dom.spec.whatwg.org/#aborting-ongoing-activities>).
//!
//! An `AbortSignal` is an event target: its generic data is the
//! [`TargetData`] of constructed event targets with a [`SignalState`]. The
//! state keeps the abort reason, the dependent signals of `AbortSignal.any()`
//! and what the signal aborts: the `fetch()` calls that were given the
//! signal (by id, `fetch.rs`), and after their responses arrived, the
//! bodies that arrive in parts ([`crate::fetch::BodyLink`], a weak hold on
//! the response), the event listeners that were added with it (the `signal`
//! option of `addEventListener`) and the pipes of streams (`pipeTo`,
//! `streams/pipe.rs`).
//!
//! Deviations: the dependent signals of a source are a strong list (the
//! standard keeps them weak), so a source with many `any()` signals keeps
//! them alive; a source holds at most [`MAX_DEPENDENTS`], and a signal at
//! most [`MAX_ABORT_LISTENERS`] listener registrations and as many pipes
//! and response bodies (further ones are not tracked, with a warning; once
//! per signal for the bodies). `AbortSignal.timeout()` signals live until
//! their timer task runs; at most [`MAX_TIMEOUT_SIGNALS`] wait at a time.

use swb_js::{Gc, GenericData, HostData, Object, Runtime, Tracer, Value, VmError, VmResult};

use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::event_loop::Task;
use crate::events::{Extra, TargetData};
use crate::generated as g;
use crate::state::{WebState, state_mut};

/// The most dependent signals (`AbortSignal.any()`) that one source signal
/// keeps.
pub(crate) const MAX_DEPENDENTS: usize = 1 << 16;

/// The most listener registrations (`addEventListener` with `signal`) that
/// one signal tracks.
pub(crate) const MAX_ABORT_LISTENERS: usize = 1 << 16;

/// The most `AbortSignal.timeout()` signals that wait for their timer.
pub(crate) const MAX_TIMEOUT_SIGNALS: usize = 1 << 18;

/// A listener that goes away when the signal aborts.
#[derive(Debug)]
struct ListenerRef {
    target: Gc<Object>,
    kind: String,
    callback: Gc<Object>,
    capture: bool,
}

/// The state of an `AbortSignal` (DOM §3.1.2).
#[derive(Debug)]
pub(crate) struct SignalState {
    aborted: bool,
    /// The abort reason; `undefined` until the signal aborts.
    reason: Value,
    /// For a signal made by `any()`: its non-dependent source signals.
    sources: Vec<Gc<Object>>,
    /// The signals made by `any()` that follow this signal.
    dependents: Vec<Gc<Object>>,
    /// The ids of the `fetch()` calls that this signal aborts.
    fetches: Vec<u64>,
    /// The listeners that this signal removes.
    listeners: Vec<ListenerRef>,
    /// The internal objects of the pipes whose abort algorithm this signal
    /// runs (Streams `ReadableStreamPipeTo`).
    pipes: Vec<Gc<Object>>,
    /// The bodies of `fetch()` responses that this signal aborts (Fetch
    /// "abort fetch" after the response, M22 step 6). Not traced: a link
    /// holds nothing alive. The bodies that an abort can no longer change go
    /// when [`PruneSchedule`] says so ([`register_body`]).
    bodies: Vec<crate::fetch::BodyLink>,
    /// When the next registration drops the links that an abort can no
    /// longer change.
    prune: PruneSchedule,
    /// The warning that the list of bodies is full was given.
    bodies_full: bool,
}

/// The fewest links of bodies at which a registration looks for those that
/// an abort can no longer change.
const PRUNE_BODIES_FROM: usize = 64;

/// When a registration of a body looks through the list of links: after as
/// many registrations as the list kept at the last look (at least
/// [`PRUNE_BODIES_FROM`]). Below the cap this is a look each time the list
/// has doubled; at the cap, where the list cannot grow, it is one look per
/// [`MAX_ABORT_LISTENERS`] calls. So each call costs O(1) amortized, also
/// when every link stays live (M22 step 6, second review).
#[derive(Debug)]
struct PruneSchedule {
    /// The registrations since the last look.
    since: usize,
    /// The links that the last look kept, at least [`PRUNE_BODIES_FROM`].
    kept: usize,
}

impl Default for PruneSchedule {
    fn default() -> PruneSchedule {
        PruneSchedule {
            since: 0,
            kept: PRUNE_BODIES_FROM,
        }
    }
}

impl PruneSchedule {
    /// Counts one registration with `len` links in the list; true if it
    /// looks through them now (then call [`PruneSchedule::looked`]).
    fn due(&mut self, len: usize) -> bool {
        self.since = self.since.saturating_add(1);
        len >= PRUNE_BODIES_FROM && self.since >= self.kept
    }

    /// The look kept `len` links.
    fn looked(&mut self, len: usize) {
        self.since = 0;
        self.kept = len.max(PRUNE_BODIES_FROM);
    }
}

impl SignalState {
    fn new() -> SignalState {
        SignalState {
            aborted: false,
            reason: Value::Undefined,
            sources: Vec::new(),
            dependents: Vec::new(),
            fetches: Vec::new(),
            listeners: Vec::new(),
            pipes: Vec::new(),
            bodies: Vec::new(),
            prune: PruneSchedule::default(),
            bodies_full: false,
        }
    }

    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.value(self.reason);
        for object in self
            .sources
            .iter()
            .chain(&self.dependents)
            .chain(&self.pipes)
        {
            tracer.object(*object);
        }
        for listener in &self.listeners {
            tracer.object(listener.target);
            tracer.object(listener.callback);
        }
    }

    pub(crate) fn heap_size(&self) -> usize {
        64 + (self.sources.len() + self.dependents.len() + self.fetches.len() + self.pipes.len())
            * 8
            + self.bodies.len() * size_of::<crate::fetch::BodyLink>()
            + self
                .listeners
                .iter()
                .map(|l| 24 + l.kind.capacity() + 16)
                .sum::<usize>()
    }
}

/// The data of an `AbortController`: its signal.
struct ControllerData {
    signal: Gc<Object>,
}

impl GenericData for ControllerData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.signal);
    }

    fn heap_size(&self) -> usize {
        16
    }
}

/// The state of the signal object `signal`.
fn signal_state(rt: &mut Runtime, signal: Gc<Object>) -> VmResult<&mut SignalState> {
    let illegal = || VmError::type_error("Illegal invocation");
    let Some((_, HostData::Generic(handle))) = rt.host_object(signal.into()) else {
        return Err(illegal());
    };
    rt.heap_mut()
        .generic_mut::<TargetData>(handle)
        .map_err(|_| illegal())?
        .signal
        .as_deref_mut()
        .ok_or_else(illegal)
}

/// A new, not aborted `AbortSignal` (also the signal of the abort
/// controller of a writable stream's controller).
pub(crate) fn new_signal(rt: &mut Runtime, realm: u32) -> VmResult<Gc<Object>> {
    let mut data = TargetData::default();
    data.signal = Some(Box::new(SignalState::new()));
    let data = rt.alloc_host_data(data)?;
    rt.new_host_object(realm, g::ABORT_SIGNAL, data)
}

/// `AbortSignal.any(inputs)` (DOM "create a dependent abort signal"): a new
/// signal that aborts when one of `inputs` does.
pub(crate) fn any_of(rt: &mut Runtime, realm: u32, inputs: &[Gc<Object>]) -> VmResult<Gc<Object>> {
    let result = new_signal(rt, realm)?;
    // An input that is aborted makes the result aborted with its reason.
    for input in inputs {
        if is_aborted(rt, *input)? {
            let reason = reason_of(rt, *input)?;
            let state = signal_state(rt, result)?;
            state.aborted = true;
            state.reason = reason;
            return Ok(result);
        }
    }
    // The sources are the non-dependent signals (a dependent input stands
    // for its own sources).
    let mut sources: Vec<Gc<Object>> = Vec::new();
    // `contains` on the list would make this quadratic (up to 65,536
    // sources).
    let mut seen: std::collections::HashSet<Gc<Object>> = std::collections::HashSet::new();
    for input in inputs {
        let own = signal_state(rt, *input)?.sources.clone();
        let list = if own.is_empty() { vec![*input] } else { own };
        for source in list {
            if seen.insert(source) {
                sources.push(source);
            }
        }
        if sources.len() > MAX_DEPENDENTS {
            break;
        }
    }
    for source in &sources {
        let state = signal_state(rt, *source)?;
        if state.dependents.len() >= MAX_DEPENDENTS {
            log::warn!(
                "an AbortSignal keeps at most {MAX_DEPENDENTS} signals of AbortSignal.any(); a further one does not follow it"
            );
            continue;
        }
        state.dependents.push(result);
    }
    signal_state(rt, result)?.sources = sources;
    Ok(result)
}

/// A new signal that follows `source` (DOM "follow"): the signal of a
/// `Request`. Without a source it never aborts.
pub(crate) fn follow(
    rt: &mut Runtime,
    realm: u32,
    source: Option<Gc<Object>>,
) -> VmResult<Gc<Object>> {
    match source {
        Some(source) => any_of(rt, realm, &[source]),
        None => new_signal(rt, realm),
    }
}

/// `source`, or a new signal that never aborts (the signal of a
/// `fetch()` that was given none).
pub(crate) fn source_or_new(
    rt: &mut Runtime,
    realm: u32,
    source: Option<Gc<Object>>,
) -> VmResult<Gc<Object>> {
    match source {
        Some(source) => Ok(source),
        None => new_signal(rt, realm),
    }
}

/// True if `signal` (an `AbortSignal`) is aborted.
pub(crate) fn is_aborted(rt: &mut Runtime, signal: Gc<Object>) -> VmResult<bool> {
    Ok(signal_state(rt, signal)?.aborted)
}

/// The abort reason of `signal`.
pub(crate) fn reason_of(rt: &mut Runtime, signal: Gc<Object>) -> VmResult<Value> {
    Ok(signal_state(rt, signal)?.reason)
}

/// The reason for an abort without one: `AbortError` "signal is aborted
/// without reason".
fn default_reason(rt: &mut Runtime, realm: u32) -> VmResult<Value> {
    let error = b::dom_exception::create(
        rt,
        realm,
        g::DOM_EXCEPTION,
        "AbortError",
        "signal is aborted without reason",
    )?;
    Ok(error.into())
}

/// The reason of `signal abort` with `reason`: `reason`, else the default.
fn reason_or_default(rt: &mut Runtime, realm: u32, reason: Value) -> VmResult<Value> {
    if reason.is_undefined() {
        default_reason(rt, realm)
    } else {
        Ok(reason)
    }
}

/// DOM "signal abort": aborts `signal` and the signals that follow it with
/// `reason`: sets the reasons, aborts the `fetch()` calls and removes the
/// listeners, then fires `abort` at each signal in turn.
pub(crate) fn signal_abort(
    rt: &mut Runtime,
    realm: u32,
    signal: Gc<Object>,
    reason: Value,
) -> VmResult<()> {
    if signal_state(rt, signal)?.aborted {
        return Ok(());
    }
    let reason = reason_or_default(rt, realm, reason)?;
    let mut order = vec![signal];
    let mut dependents = {
        let state = signal_state(rt, signal)?;
        state.aborted = true;
        state.reason = reason;
        // The dependents stay listed: a later `any()` flattens the sources.
        state.dependents.clone()
    };
    dependents.retain(|dependent| {
        // A dependent that is aborted already (by another source) is left.
        !matches!(signal_state(rt, *dependent), Ok(s) if s.aborted)
    });
    for dependent in &dependents {
        let state = signal_state(rt, *dependent)?;
        state.aborted = true;
        state.reason = reason;
        order.push(*dependent);
    }
    // The abort steps, then the events (DOM "signal abort").
    for aborted in &order {
        run_abort_steps(rt, *aborted)?;
    }
    for aborted in order {
        fire_abort(rt, aborted)?;
    }
    Ok(())
}

/// The abort steps of one signal: the fetches, the listeners and the
/// pipes, in the order in which they were added for each kind.
fn run_abort_steps(rt: &mut Runtime, signal: Gc<Object>) -> VmResult<()> {
    let (reason, fetches, listeners, pipes, bodies) = {
        let state = signal_state(rt, signal)?;
        (
            state.reason,
            std::mem::take(&mut state.fetches),
            std::mem::take(&mut state.listeners),
            std::mem::take(&mut state.pipes),
            std::mem::take(&mut state.bodies),
        )
    };
    // Out of the state, nothing else may hold the pipes.
    for pipe in &pipes {
        b::keep(rt, (*pipe).into());
    }
    for id in fetches {
        crate::fetch::abort_fetch(rt, id, reason)?;
    }
    for link in &bodies {
        crate::fetch::abort_body(rt, link)?;
    }
    for listener in listeners {
        crate::events::remove_listener(
            rt,
            listener.target,
            &listener.kind,
            listener.callback,
            listener.capture,
        )?;
    }
    for pipe in pipes {
        crate::streams::pipe_signal_aborted(rt, pipe)?;
    }
    Ok(())
}

/// Adds the abort algorithm of a pipe (its internal object) to `signal`.
pub(crate) fn add_pipe(rt: &mut Runtime, signal: Gc<Object>, pipe: Gc<Object>) -> VmResult<()> {
    let state = signal_state(rt, signal)?;
    if state.pipes.len() >= MAX_ABORT_LISTENERS {
        log::warn!(
            "an AbortSignal tracks at most {MAX_ABORT_LISTENERS} pipes; a further one does not stop when it aborts"
        );
        return Ok(());
    }
    state.pipes.push(pipe);
    Ok(())
}

/// Removes the abort algorithm of a pipe that ended from `signal`.
pub(crate) fn remove_pipe(rt: &mut Runtime, signal: Gc<Object>, pipe: Gc<Object>) {
    if let Ok(state) = signal_state(rt, signal)
        && let Some(position) = state.pipes.iter().rposition(|&p| p == pipe)
    {
        state.pipes.remove(position);
    }
}

/// Fires the trusted event `abort` at `signal`.
fn fire_abort(rt: &mut Runtime, signal: Gc<Object>) -> VmResult<()> {
    crate::events::fire_at_object(rt, signal, g::EVENT, "abort", false, Extra::None)?;
    Ok(())
}

/// Registers the `fetch()` with id `id` to be aborted by `signal`.
pub(crate) fn register_fetch(rt: &mut Runtime, signal: Gc<Object>, id: u64) -> VmResult<()> {
    signal_state(rt, signal)?.fetches.push(id);
    Ok(())
}

/// Registers the body of the response `response` of a `fetch()`, which
/// `signal` aborts (an `AbortError` errors its stream, and the download
/// stops). Nothing for a response without a body from the network.
///
/// The list holds no response alive ([`crate::fetch::BodyLink`]). When
/// [`PruneSchedule`] says so, the links that an abort can no longer change
/// go (a collected response whose body nobody reads, a body read to the end
/// or cancelled), so a signal that many `fetch()` calls share stays small
/// (M22 step 6 review).
pub(crate) fn register_body(
    rt: &mut Runtime,
    signal: Gc<Object>,
    response: Gc<Object>,
) -> VmResult<()> {
    let Some(link) = crate::fetch::BodyLink::new(rt, response) else {
        return Ok(());
    };
    let state = signal_state(rt, signal)?;
    if state.prune.due(state.bodies.len()) {
        state.bodies.retain(crate::fetch::BodyLink::is_live);
        state.prune.looked(state.bodies.len());
    }
    if state.bodies.len() >= MAX_ABORT_LISTENERS {
        if !std::mem::replace(&mut state.bodies_full, true) {
            log::warn!(
                "an AbortSignal tracks at most {MAX_ABORT_LISTENERS} response bodies; further ones do not stop when it aborts"
            );
        }
        return Ok(());
    }
    state.bodies.push(link);
    Ok(())
}

/// Removes the registration of a `fetch()` that ended.
pub(crate) fn unregister_fetch(rt: &mut Runtime, signal: Gc<Object>, id: u64) {
    if let Ok(state) = signal_state(rt, signal)
        && let Some(position) = state.fetches.iter().rposition(|&f| f == id)
    {
        state.fetches.swap_remove(position);
    }
}

/// The `signal` option of `addEventListener`: `signal` removes the
/// listener when it aborts.
pub(crate) fn remove_on_abort(
    rt: &mut Runtime,
    signal: Gc<Object>,
    target: Gc<Object>,
    kind: &str,
    callback: Gc<Object>,
    capture: bool,
) -> VmResult<()> {
    let state = signal_state(rt, signal)?;
    if state.listeners.len() >= MAX_ABORT_LISTENERS {
        log::warn!(
            "an AbortSignal tracks at most {MAX_ABORT_LISTENERS} listeners; a further one stays after an abort"
        );
        return Ok(());
    }
    state.listeners.push(ListenerRef {
        target,
        kind: kind.to_owned(),
        callback,
        capture,
    });
    Ok(())
}

/// A task of `AbortSignal.timeout()` came due: abort the signal with a
/// `TimeoutError`.
pub(crate) fn timeout_fired(rt: &mut Runtime, id: u64) -> VmResult<()> {
    let Some(signal) = state_mut(rt)?.doc.signal_timeouts.remove(&id) else {
        return Ok(());
    };
    // Out of the table, the signal lives as long as the task's scope (the
    // page may hold it only through its listeners).
    rt.heap_mut().record(signal);
    let realm = crate::state::doc_realm(rt)?;
    let error = b::dom_exception::create(
        rt,
        realm,
        g::DOM_EXCEPTION,
        "TimeoutError",
        "signal timed out",
    )?;
    signal_abort(rt, realm, signal, error.into())
}

impl g::abort_controller::AbortControllerImpl for WebState {
    fn constructor(cx: &mut Cx<'_>) -> b::Result<Gc<Object>> {
        let realm = cx.realm();
        let signal = new_signal(cx.rt, realm)?;
        // The signal is only in a local until the controller holds it.
        let data = cx.rt.alloc_host_data(ControllerData { signal })?;
        Ok(cx.new_instance::<WebState>(data)?)
    }

    fn signal(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        controller(cx.rt, this)
    }

    fn abort(cx: &mut Cx<'_>, this: Platform, reason: Value) -> b::Result<()> {
        let signal = controller(cx.rt, this)?;
        let realm = cx.realm();
        Ok(signal_abort(cx.rt, realm, signal, reason)?)
    }
}

/// The signal of the controller `this`.
fn controller(rt: &Runtime, this: Platform) -> b::Result<Gc<Object>> {
    Ok(b::glue::generic_data::<ControllerData>(rt, this)?.signal)
}

impl g::abort_signal::AbortSignalImpl for WebState {
    fn aborted(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        Ok(is_aborted(cx.rt, this.object)?)
    }

    fn reason(cx: &mut Cx<'_>, this: Platform) -> b::Result<Value> {
        Ok(reason_of(cx.rt, this.object)?)
    }

    fn abort(cx: &mut Cx<'_>, reason: Value) -> b::Result<Gc<Object>> {
        let realm = cx.realm();
        let signal = new_signal(cx.rt, realm)?;
        let reason = reason_or_default(cx.rt, realm, reason)?;
        let state = signal_state(cx.rt, signal)?;
        state.aborted = true;
        state.reason = reason;
        Ok(signal)
    }

    fn timeout(cx: &mut Cx<'_>, milliseconds: u64) -> b::Result<Gc<Object>> {
        let realm = cx.realm();
        let signal = new_signal(cx.rt, realm)?;
        let state = state_mut(cx.rt)?;
        if state.doc.signal_timeouts.len() >= MAX_TIMEOUT_SIGNALS {
            log::warn!(
                "a document has more than {MAX_TIMEOUT_SIGNALS} AbortSignal.timeout() signals"
            );
            return Err(cx
                .rt
                .terminate("too many AbortSignal.timeout() signals in the document")
                .into());
        }
        state.doc.next_timeout_signal += 1;
        let id = state.doc.next_timeout_signal;
        state.doc.signal_timeouts.insert(id, signal);
        let due = state.doc.clock.page_now() + milliseconds as f64;
        state.event_loop.tasks.push(due, Task::AbortTimeout(id));
        Ok(signal)
    }

    fn any(cx: &mut Cx<'_>, signals: Vec<Platform>) -> b::Result<Gc<Object>> {
        let realm = cx.realm();
        let inputs: Vec<Gc<Object>> = signals.iter().map(|s| s.object).collect();
        Ok(any_of(cx.rt, realm, &inputs)?)
    }

    fn throw_if_aborted(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        if is_aborted(cx.rt, this.object)? {
            let reason = reason_of(cx.rt, this.object)?;
            return Err(Exception::Js(VmError::Throw(reason)));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Links that all stay live: the list grows to the cap, with a look each
    /// time it has doubled, and then one look per `MAX_ABORT_LISTENERS`
    /// calls, not one per call.
    #[test]
    fn the_list_of_bodies_is_looked_through_once_per_its_length_of_calls() {
        let mut schedule = PruneSchedule::default();
        let mut looks_at = Vec::new();
        for len in 0..MAX_ABORT_LISTENERS {
            if schedule.due(len) {
                schedule.looked(len);
                looks_at.push(len);
            }
        }
        let doubling: Vec<usize> = (6..16).map(|bit| 1 << bit).collect();
        assert_eq!(looks_at, doubling);
        let mut looks = 0;
        for _ in 0..3 * MAX_ABORT_LISTENERS {
            if schedule.due(MAX_ABORT_LISTENERS) {
                schedule.looked(MAX_ABORT_LISTENERS);
                looks += 1;
            }
        }
        assert_eq!(looks, 3);
    }
}
