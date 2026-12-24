//! The documents of a runtime (ADR 0031 section 5): the current document and
//! how a native enters another one ([`enter_call`], [`leave`]), the keys, the
//! realms and the `WindowProxy` of each document, adding, reusing and
//! retiring documents, and the lookups by key, realm and function.

use std::rc::Rc;

use swb_dom::NodeId;
use swb_js::{Gc, HostData, NativeCall, Object, Runtime, Value, VmError, VmResult};

use super::{
    DocKey, DocState, NO_DOCUMENT, NO_DOCUMENT_FOR_KEY, NOT_A_NODE, WebState, engine_mut,
    ensure_lent, state, state_mut,
};
use crate::bindings as b;
use crate::clock::DocumentClock;
use crate::generated as g;
use crate::host::EngineHost;

/// What [`enter_call`] found: the document and the receiver to go back to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entered {
    /// The document to go back to, or `DocKey::MAX` to stay.
    document: DocKey,
    /// The value of [`WebState::receiver`] to go back to, or `u32::MAX` to
    /// keep it.
    receiver: u32,
}

/// [`Entered`] when no switch happened.
pub(crate) const NO_SWITCH: Entered = Entered {
    document: DocKey::MAX,
    receiver: u32::MAX,
};

/// [`WebState::receiver`] of a native whose `this` lives in the realm of its
/// document, and outside natives.
const NO_RECEIVER: u32 = u32::MAX - 1;

/// Makes the document `key` the current one; returns the one it replaced.
fn switch_to(state: &mut WebState, key: DocKey) -> VmResult<DocKey> {
    let old = state.doc.key;
    if old == key {
        return Ok(old);
    }
    let Some(mut next) = state.docs.get_mut(key as usize).and_then(Option::take) else {
        return Err(VmError::type_error(NO_DOCUMENT_FOR_KEY));
    };
    if next.host.is_none() && !next.retired {
        borrow_document(state, &mut next);
    }
    state.console_frame.set(next.frame);
    let previous = std::mem::replace(&mut state.doc, next);
    if let Some(slot) = state.docs.get_mut(old as usize) {
        *slot = Some(previous);
    }
    state.event_loop.tasks.set_document(key);
    Ok(old)
}

/// A document that a task reaches for the first time comes from the page's
/// frame registry, and goes back at the end of the task. So a task costs only
/// what it touches, whatever the number of documents with a realm.
pub(super) fn borrow_document(state: &mut WebState, record: &mut DocState) {
    let Some(frames) = &state.frame_host else {
        return;
    };
    let Ok(mut frames) = frames.try_borrow_mut() else {
        log::warn!("the frame registry is in use: a document is not available");
        return;
    };
    let key = crate::runtime::DocumentKey::of(record.key);
    if let Some(mut host) = frames.take_document(record.frame, key) {
        host.use_blob_urls(&state.blob_urls);
        record.host = Some(host);
        record.note_storage_key();
        state.lent.push(record.key);
        install_reaction_sink(state, record);
    }
}

/// Gives the lent document `record` the dispatcher as its mutation sink if
/// the agent has custom element definitions and the document has none yet
/// (ADR 0035 section 7): the reactions of its changes need it.
pub(crate) fn install_reaction_sink(state: &WebState, record: &mut DocState) {
    if record.mutation_sink || !state.custom.reactions.borrow().has_definitions() {
        return;
    }
    let sink = crate::mutation_observer::make_sink(state, record.key);
    if let Some(host) = record.host.as_mut() {
        host.dom_mut().set_mutation_sink(Some(Box::new(sink)));
        record.mutation_sink = true;
    }
}

/// The first definition of the agent: every lent document gets the dispatcher.
pub(crate) fn install_reaction_sinks(rt: &mut Runtime) -> VmResult<()> {
    crate::mutation_observer::install_sink(rt, false)?;
    let state = state_mut(rt)?;
    for index in 0..state.docs.len() {
        let Some(mut record) = state.docs.get_mut(index).and_then(Option::take) else {
            continue;
        };
        install_reaction_sink(state, &mut record);
        if let Some(slot) = state.docs.get_mut(index) {
            *slot = Some(record);
        }
    }
    Ok(())
}

/// The current document gets its host from the registry if it has none: a
/// runtime other than the top level's has no document that the page lends, so
/// a task that starts in the document that is already current borrows it here.
pub(crate) fn ensure_current_lent(rt: &mut Runtime) {
    let Ok(state) = state_mut(rt) else {
        return;
    };
    if state.doc.host.is_some() || state.doc.retired {
        return;
    }
    let (frame, key) = (state.doc.frame, state.doc.key);
    let Some(frames) = state.frame_host.clone() else {
        return;
    };
    let Ok(mut frames) = frames.try_borrow_mut() else {
        log::warn!("the frame registry is in use: a document is not available");
        return;
    };
    if let Some(mut host) = frames.take_document(frame, crate::runtime::DocumentKey::of(key)) {
        host.use_blob_urls(&state.blob_urls);
        state.doc.host = Some(host);
        state.doc.note_storage_key();
        state.lent.push(key);
        let mut record = std::mem::take(&mut state.doc);
        install_reaction_sink(state, &mut record);
        state.doc = record;
    }
}

/// The document of a realm.
pub(crate) fn document_of_realm(state: &WebState, realm: u32) -> DocKey {
    state
        .realm_docs
        .get(realm as usize)
        .copied()
        .unwrap_or(state.doc.key)
}

/// The place of a node now: `document` and `node`, or where the node went if
/// it moved to another document. Each id on a chain of moves then names the place
/// at once, so a chain is walked once, however long it is and however often a stale
/// id is read.
pub(crate) fn settled(state: &mut WebState, document: DocKey, node: NodeId) -> (DocKey, NodeId) {
    let mut at = (document, node);
    let mut chain = Vec::new();
    while let Some(&next) = document_ref(state, at.0).and_then(|d| d.moved.get(&at.1)) {
        chain.push(at);
        at = next;
    }
    if chain.len() > 1 {
        for (document, id) in chain {
            if let Some(record) = document_mut(state, document) {
                record.moved.insert(id, at);
            }
        }
    }
    at
}

/// The document of a platform object: the one in the host data word of a
/// node's wrapper (and the other objects that name a node with their word),
/// the one in the data of an object that names a node there, else the document
/// of the object's realm. `None` for another value. An object whose node moved
/// gets the node's new place here, at its first use.
fn document_of_object(rt: &mut Runtime, value: Value) -> VmResult<Option<DocKey>> {
    let Some((_, data)) = rt.host_object(value) else {
        return Ok(None);
    };
    match data {
        HostData::Word(word) if HostData::Word(word) != NOT_A_NODE => {
            return Ok(Some(b::node_document(word)));
        }
        HostData::Generic(handle) => {
            if let Some(key) = settle_generic(rt, handle)? {
                return Ok(Some(key));
            }
        }
        HostData::Word(_) => {}
    }
    let state = state(rt)?;
    Ok(rt
        .host_object_realm(value)
        .map(|realm| document_of_realm(state, realm)))
}

/// The document of generic data that names a node, with the node's new place if
/// it moved. `None` for other data.
pub(crate) fn settle_generic(
    rt: &mut Runtime,
    handle: Gc<swb_js::Generic>,
) -> VmResult<Option<DocKey>> {
    let Some(word) = rt.heap().generic_host_word(handle)? else {
        return Ok(None);
    };
    let Some((document, node)) = b::word_parts(word) else {
        return Ok(None);
    };
    let (key, now) = settled(state_mut(rt)?, document, node);
    if (key, now) != (document, node) {
        rt.heap_mut()
            .set_generic_host_word(handle, b::word_of(key, now))?;
    }
    Ok(Some(key))
}

/// The start of a native of the glue (ADR 0031 section 5): the document of
/// its `this`, or without a platform object as `this` the document of the
/// function's realm, becomes the current one. Give the result to [`leave`].
/// With one document in the runtime, this is one comparison.
#[inline]
pub(crate) fn enter_call(rt: &mut Runtime, call: &NativeCall) -> VmResult<Entered> {
    if !rt.host_flag() {
        return Ok(NO_SWITCH);
    }
    switch_for_call(rt, call)
}

/// [`enter_call`] of a runtime with several documents.
#[cold]
#[inline(never)]
fn switch_for_call(rt: &mut Runtime, call: &NativeCall) -> VmResult<Entered> {
    let key = match document_of_object(rt, call.this())? {
        Some(key) => key,
        None => document_of_realm(state(rt)?, call.realm()),
    };
    // A `NodeIterator` or `TreeWalker` of one realm walks the nodes of another document (its
    // root's); the wrappers it makes belong to that document's realm
    // (measured).
    let realm = match rt.host_object(call.this()) {
        Some((class, _)) if class == g::NODE_ITERATOR || class == g::TREE_WALKER => None,
        _ => rt.host_object_realm(call.this()),
    };
    enter_document(rt, key, realm)
}

/// Makes `key` the current document, and `realm`, if it is another realm than
/// the document's, the realm of the objects that the native makes.
pub(super) fn enter_document(
    rt: &mut Runtime,
    key: DocKey,
    realm: Option<u32>,
) -> VmResult<Entered> {
    let receiver = match realm {
        Some(realm) if realm != realm_of_document(rt, key)? => realm,
        _ => NO_RECEIVER,
    };
    let state = state_mut(rt)?;
    let old_receiver = std::mem::replace(&mut state.receiver, receiver);
    let document = if state.doc.key == key {
        DocKey::MAX
    } else {
        switch_to(state, key)?
    };
    Ok(Entered {
        document,
        receiver: if old_receiver == receiver {
            u32::MAX
        } else {
            old_receiver
        },
    })
}

/// The start of a hook of the platform object `object` (a legacy platform
/// object, the named properties object): as [`enter_call`], by the object.
#[inline]
pub(crate) fn enter_object(rt: &mut Runtime, object: Gc<Object>) -> VmResult<Entered> {
    if !rt.host_flag() {
        return Ok(NO_SWITCH);
    }
    switch_for_object(rt, object)
}

/// [`enter_object`] of a runtime with several documents.
#[cold]
#[inline(never)]
fn switch_for_object(rt: &mut Runtime, object: Gc<Object>) -> VmResult<Entered> {
    let Some(key) = document_of_object(rt, object.into())? else {
        return Ok(NO_SWITCH);
    };
    let realm = rt.host_object_realm(object.into());
    enter_document(rt, key, realm)
}

/// The start of a function that belongs to `realm` and has no platform
/// object (the mutation observer microtask): as [`enter_call`], by the realm.
pub(crate) fn enter_realm(rt: &mut Runtime, realm: u32) -> VmResult<Entered> {
    if !rt.host_flag() {
        return Ok(NO_SWITCH);
    }
    let key = document_of_realm(state(rt)?, realm);
    switch_if_other(rt, key)
}

/// Makes `key` the current document if it is not; the [`Entered`] for it.
pub(crate) fn switch_if_other(rt: &mut Runtime, key: DocKey) -> VmResult<Entered> {
    if state(rt)?.doc.key == key {
        return Ok(NO_SWITCH);
    }
    enter_document(rt, key, None)
}

/// The end of a native or a hook: back to the document that [`enter_call`]
/// or [`enter_object`] found.
#[inline]
pub(crate) fn leave(rt: &mut Runtime, entered: Entered) {
    if entered != NO_SWITCH {
        leave_switched(rt, entered);
    }
}

/// [`leave`] after a switch.
#[cold]
#[inline(never)]
fn leave_switched(rt: &mut Runtime, entered: Entered) {
    let Ok(state) = state_mut(rt) else {
        return;
    };
    if entered.receiver != u32::MAX {
        state.receiver = entered.receiver;
    }
    if entered.document != DocKey::MAX
        && let Err(error) = switch_to(state, entered.document)
    {
        log::warn!("the document of a native is gone: {error:?}");
    }
}

/// The current document's key.
pub(crate) fn document_key(rt: &Runtime) -> VmResult<DocKey> {
    Ok(state(rt)?.doc.key)
}

/// The realm of the current document.
pub(crate) fn doc_realm(rt: &Runtime) -> VmResult<u32> {
    Ok(state(rt)?.doc.realm)
}

/// The document of the realm of a function (Web IDL "associated realm" of a
/// callback); the current document for an object that is no function.
pub(crate) fn document_of_function(rt: &Runtime, function: Gc<Object>) -> VmResult<DocKey> {
    let state = state(rt)?;
    if !rt.host_flag() {
        return Ok(state.doc.key);
    }
    Ok(match rt.function_realm_of(function.into()) {
        Some(realm) => document_of_realm(state, realm),
        None => state.doc.key,
    })
}

/// The current event of the window of the document `key`.
pub(crate) fn current_event_of(rt: &Runtime, key: DocKey) -> VmResult<Option<Gc<Object>>> {
    Ok(document_ref(state(rt)?, key).and_then(|record| record.current_event))
}

/// Sets the current event of the window of the document `key`.
pub(crate) fn set_current_event_of(
    rt: &mut Runtime,
    key: DocKey,
    event: Option<Gc<Object>>,
) -> VmResult<()> {
    if let Some(record) = document_mut(state_mut(rt)?, key) {
        record.current_event = event;
    }
    Ok(())
}

/// The realm of the objects that a native makes: the realm of its `this`,
/// which is the realm of its document except for a node that moved (measured).
pub(crate) fn objects_realm(rt: &Runtime) -> VmResult<u32> {
    let state = state(rt)?;
    Ok(if state.receiver == NO_RECEIVER {
        state.doc.realm
    } else {
        state.receiver
    })
}

/// The `WindowProxy` of the current document's `Window`: the global this
/// value of its realm.
pub(crate) fn window_proxy(rt: &Runtime) -> VmResult<Gc<Object>> {
    rt.global_this(doc_realm(rt)?)
}

/// The `Window` of the current document: the global object of its realm.
pub(crate) fn window_global(rt: &Runtime) -> VmResult<Gc<Object>> {
    rt.global(doc_realm(rt)?)
}

/// The realm of the document `key`.
fn realm_of_document(rt: &Runtime, key: DocKey) -> VmResult<u32> {
    document_ref(state(rt)?, key)
        .map(|doc| doc.realm)
        .ok_or(VmError::type_error(NO_DOCUMENT_FOR_KEY))
}

/// The `WindowProxy` of the document `key`.
pub(crate) fn window_proxy_of(rt: &Runtime, key: DocKey) -> VmResult<Gc<Object>> {
    rt.global_this(realm_of_document(rt, key)?)
}

/// The `Window` of the document `key`.
pub(crate) fn global_of(rt: &Runtime, key: DocKey) -> VmResult<Gc<Object>> {
    rt.global(realm_of_document(rt, key)?)
}

/// The host data of the wrapper of `node` of the current document.
pub(crate) fn node_data_here(rt: &Runtime, node: NodeId) -> VmResult<HostData> {
    Ok(b::node_data_in(document_key(rt)?, node))
}

/// Registers the realm `realm` of a new document with the frame `frame`:
/// the record of the document, the `WindowProxy` of the frame (one per
/// frame: an existing one gets the new `Window` as its target), the global
/// this value of the realm. The first document of a runtime replaces the
/// empty record. Returns the key.
pub(crate) fn add_document(
    rt: &mut Runtime,
    realm: u32,
    frame: u32,
    clock: DocumentClock,
) -> VmResult<DocKey> {
    let global = rt.global(realm)?;
    let known = state(rt)?.window_proxies.get(&frame).copied();
    let proxy = match known {
        Some(proxy) => {
            rt.set_window_proxy_target(proxy, Some(global))?;
            proxy
        }
        None => rt.new_window_proxy(frame, Some(global))?,
    };
    state_mut(rt)?.window_proxies.insert(frame, proxy);
    let key = add_record(rt, realm, frame, clock)?;
    rt.set_global_this(realm, proxy)?;
    Ok(key)
}

/// Registers the realm 0 of a worker's runtime: the record of its empty
/// document. The global object stays the global this value of the realm (a
/// worker has no `WindowProxy`).
pub(crate) fn add_worker(rt: &mut Runtime, clock: DocumentClock) -> VmResult<()> {
    add_record(rt, 0, 0, clock).map(drop)
}

/// The record of a new document of the realm `realm`, which has the host
/// flag of a runtime with several documents if it is not the only one.
fn add_record(rt: &mut Runtime, realm: u32, frame: u32, clock: DocumentClock) -> VmResult<DocKey> {
    let signal = rt.host_signal_cell();
    let state = state_mut(rt)?;
    let first = state.realm_docs.is_empty();
    if first {
        state.mutation = crate::mutation_observer::MutationState::new(signal);
        state.receiver = NO_RECEIVER;
    }
    let key = if first {
        0
    } else {
        DocKey::try_from(state.docs.len()).map_err(|_| VmError::type_error("too many documents"))?
    };
    let record = Box::new(DocState {
        key,
        realm,
        frame,
        clock,
        ..DocState::default()
    });
    if first {
        state.doc = record;
        state.docs.push(None);
    } else {
        state.docs.push(Some(record));
    }
    if state.realm_docs.len() <= realm as usize {
        state.realm_docs.resize(realm as usize + 1, 0);
    }
    if let Some(slot) = state.realm_docs.get_mut(realm as usize) {
        *slot = key;
    }
    // A first document of another frame than the top level needs the paths of
    // several documents too: its viewport comes from its parent, and its host
    // comes from the registry.
    let several = state.docs.len() > 1 || frame != 0;
    rt.set_host_flag(several);
    Ok(key)
}

/// The number of realms that the runtime has made.
pub(crate) fn realm_count(state: &WebState) -> usize {
    state.realm_docs.len()
}

/// HTML "initial about:blank" reuse: the document of frame `frame` is
/// replaced, and the new one keeps the `Window` of the old one (measured:
/// the expando, the timers and the listeners of the window stay). The old
/// document's nodes stay in the old record with the old key, so their wrappers
/// stay valid; what belongs to the window moves to a new record.
pub(crate) fn reuse_window(rt: &mut Runtime, old_key: DocKey) -> VmResult<DocKey> {
    let state = state_mut(rt)?;
    let key = DocKey::try_from(state.docs.len())
        .map_err(|_| VmError::type_error("too many documents"))?;
    let Some(old) = document_mut(state, old_key) else {
        return Err(VmError::type_error(NO_DOCUMENT_FOR_KEY));
    };
    let realm = old.realm;
    let record = Box::new(DocState {
        key,
        realm,
        frame: old.frame,
        clock: old.clock.clone(),
        scripts_off: old.scripts_off,
        handlers: old.handlers.take_window_part(),
        window_listeners: std::mem::take(&mut old.window_listeners),
        listener_count: old.listener_count,
        timers: std::mem::take(&mut old.timers),
        performance: old.performance.take(),
        perf: std::mem::take(&mut old.perf),
        idle: std::mem::take(&mut old.idle),
        navigator: old.navigator.take(),
        crypto: old.crypto.take(),
        subtle: old.subtle.take(),
        clipboard: old.clipboard.take(),
        indexed_db: old.indexed_db.take(),
        storage_manager: old.storage_manager.take(),
        network_information: old.network_information.take(),
        location: old.location.take(),
        history: old.history.take(),
        history_state: old.history_state.take(),
        screen: old.screen.take(),
        screen_orientation: old.screen_orientation.take(),
        animation_frames: std::mem::take(&mut old.animation_frames),
        wasm_jobs: std::mem::take(&mut old.wasm_jobs),
        media_queries: std::mem::take(&mut old.media_queries),
        media_query_count: old.media_query_count,
        signal_timeouts: std::mem::take(&mut old.signal_timeouts),
        next_timeout_signal: old.next_timeout_signal,
        fetches: std::mem::take(&mut old.fetches),
        readers: std::mem::take(&mut old.readers),
        next_reader: old.next_reader,
        messages: std::mem::take(&mut old.messages),
        plugins: old.plugins.take(),
        mime_types: old.mime_types.take(),
        ..DocState::default()
    });
    old.forward = Some(key);
    state.docs.push(Some(record));
    if let Some(slot) = state.realm_docs.get_mut(realm as usize) {
        *slot = key;
    }
    Ok(key)
}

/// Retires the document `key` (ADR 0031 section 5): its frame is gone or has
/// another document. With `doc`, the engine hands over the document, which it
/// no longer holds; else the document is lent and stays here. What waits to
/// run goes: its tasks are dropped when their time comes, its timers and
/// callbacks here, its messages and the ports of its window (a window that went on
/// with another document took them along, `reuse_window`). The document stays readable
/// while the realm lives.
pub(crate) fn retire_document(
    rt: &mut Runtime,
    key: DocKey,
    doc: Option<Box<dyn EngineHost>>,
) -> VmResult<()> {
    let state = state_mut(rt)?;
    state.lent.retain(|&k| k != key);
    let ports = Rc::clone(&state.ports);
    let Some(record) = document_mut(state, key) else {
        return Ok(());
    };
    if let Some(doc) = doc {
        record.host = Some(doc);
    }
    record.retired = true;
    let ended = record.forward.is_none().then_some(record.realm);
    if let Some(realm) = ended {
        ports.close_realm(realm);
    }
    record.messages = crate::messaging::Messages::default();
    record.storage_events = crate::storage_events::StorageEvents::default();
    record.timers.retire();
    record.idle = crate::idle_callbacks::IdleCallbacks::default();
    record.animation_frames = crate::animation_frames::AnimationFrames::default();
    record.wasm_jobs = crate::wasm::Jobs::default();
    record.media_queries.clear();
    record.io = crate::intersection_observer::IoState::default();
    record.ro = crate::resize_observer::RoState::default();
    record.scripts.retire();
    if let Some(host) = record.host.as_deref_mut() {
        host.retire();
    }
    if let Some(realm) = ended {
        state.workers.end_realm(realm);
        crate::web_socket::end(rt, Some(realm));
        crate::event_source::end(rt, Some(realm));
        crate::indexed_db::end_realm(rt, realm);
    }
    Ok(())
}

/// The document that a task of the document `key` runs in: the one that
/// took over its window, and `None` for a retired document.
pub(crate) fn task_document(state: &WebState, key: DocKey) -> Option<DocKey> {
    let mut at = key;
    // A chain of takeovers is at most a few long; the bound keeps a bug from
    // spinning.
    for _ in 0..8 {
        let record = document_ref(state, at)?;
        match record.forward {
            Some(next) => at = next,
            None if record.retired => return None,
            None => return Some(at),
        }
    }
    None
}

/// The record of a document.
pub(crate) fn document_ref(state: &WebState, key: DocKey) -> Option<&DocState> {
    if state.doc.key == key {
        return Some(&state.doc);
    }
    state.docs.get(key as usize)?.as_deref()
}

/// The key of the document of the realm of the code that called the running
/// native (HTML's "incumbent" settings object).
pub(crate) fn caller_key(rt: &Runtime) -> VmResult<DocKey> {
    Ok(document_of_realm(state(rt)?, rt.caller_realm()))
}

/// The key of the document of the realm of the running code (HTML's "current"
/// settings object; a native runs in the realm of its function).
pub(crate) fn running_key(rt: &Runtime) -> VmResult<DocKey> {
    Ok(document_of_realm(state(rt)?, rt.running_realm()))
}

/// The key of the document of the script at the bottom of the stack (HTML's
/// "entry" settings object).
pub(crate) fn entry_key(rt: &Runtime) -> VmResult<DocKey> {
    Ok(document_of_realm(state(rt)?, rt.entry_realm()))
}

/// The serialized origin of the document `key`.
pub(crate) fn origin_of_document(rt: &mut Runtime, key: DocKey) -> VmResult<String> {
    ensure_lent(rt, key)?;
    document_ref(state(rt)?, key)
        .and_then(|record| record.host.as_deref())
        .map(EngineHost::origin_text)
        .ok_or(VmError::type_error(NO_DOCUMENT))
}

/// The number of the frame of the document `key`.
pub(crate) fn frame_of_document(rt: &Runtime, key: DocKey) -> VmResult<u32> {
    document_ref(state(rt)?, key)
        .map(|record| record.frame)
        .ok_or(VmError::type_error(NO_DOCUMENT_FOR_KEY))
}

/// The document of the realm of the code that called the running native.
pub(crate) fn caller_document(rt: &Runtime) -> VmResult<&DocState> {
    let state = state(rt)?;
    let key = document_of_realm(state, rt.caller_realm());
    document_ref(state, key).ok_or(VmError::type_error(NO_DOCUMENT_FOR_KEY))
}

/// The documents of the binding state, for [`crate::host::FrameHost::update_viewports`].
pub(crate) struct Hosts<'a>(pub(crate) &'a mut WebState);

impl crate::host::LentDocuments for Hosts<'_> {
    fn lent_host(&mut self, key: crate::runtime::DocumentKey) -> Option<&mut dyn EngineHost> {
        document_mut(self.0, key.raw())?.host.as_deref_mut()
    }
}

/// The current document's host, with its viewport current: a read of the
/// geometry of a frame document needs the layout of the documents above it,
/// because the frame's viewport comes from its parent (ADR 0031 section 4;
/// measured: a change of the `iframe`'s style shows at once in the frame).
/// Each geometry query of the bindings goes through here. A runtime with one
/// document pays one comparison.
#[inline]
pub(crate) fn engine_laid_out(rt: &mut Runtime) -> VmResult<&mut dyn EngineHost> {
    if rt.host_flag() {
        update_frame_viewports(rt)?;
    }
    engine_mut(rt)
}

/// Runs `change` with the frame registry and the documents that this runtime
/// holds. Without a registry, nothing happens.
pub(crate) fn with_registry_and_documents(
    rt: &mut Runtime,
    change: impl FnOnce(&mut dyn crate::host::FrameHost, &mut Hosts<'_>),
) -> VmResult<()> {
    let state = state_mut(rt)?;
    let Some(frames) = state.frame_host.clone() else {
        return Ok(());
    };
    let mut frames = frames
        .try_borrow_mut()
        .map_err(|_| VmError::invariant("the frame registry is in use"))?;
    change(&mut *frames, &mut Hosts(state));
    Ok(())
}

/// See [`engine_laid_out`].
#[cold]
fn update_frame_viewports(rt: &mut Runtime) -> VmResult<()> {
    let state = state_mut(rt)?;
    if state.doc.frame == 0 || state.doc.retired {
        return Ok(());
    }
    let Some(frames) = state.frame_host.clone() else {
        return Ok(());
    };
    let frame = state.doc.frame;
    let mut frames = frames
        .try_borrow_mut()
        .map_err(|_| VmError::type_error("the frame registry is in use"))?;
    frames.update_viewports(frame, &mut Hosts(state));
    Ok(())
}

/// The record of a document, for the host: its lent state goes in and out.
pub(crate) fn document_mut(state: &mut WebState, key: DocKey) -> Option<&mut DocState> {
    if state.doc.key == key {
        return Some(&mut state.doc);
    }
    state.docs.get_mut(key as usize)?.as_deref_mut()
}
