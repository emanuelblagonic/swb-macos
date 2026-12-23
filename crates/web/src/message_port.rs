//! `MessageChannel` and `MessagePort` (HTML §9.5,
//! <https://html.spec.whatwg.org/multipage/web-messaging.html#message-channels>;
//! ADR 0031 section 7).
//!
//! **Hub and runtimes.** A page has one [`PortHub`] of plain data, which its runtimes
//! share (`PageShared`), also those of workers on threads of their own: each port has an
//! id that is unique in the page and never reused, and an `Entry` (`hub.rs`): the
//! entangled port, the queue of waiting messages (serialization records, [`Serialized`]),
//! whether the queue is enabled, and the tag of the runtime that holds its object (`None`
//! while the port travels in a message). A record holds port ids and no object, so it can
//! go to any runtime as it is, and the queue of a port stays where it is when the port
//! moves. What belongs to one runtime is in that runtime's [`Ports`]: the table of port
//! objects (a `Gc` and a realm), which is the only way from an id to an object, and the
//! budget.
//!
//! The port object is a host object of its realm; its [`PortState`] (in the generic
//! data of the event target) holds the id and a share of the [`Ports`]. A transfer
//! detaches the sender's object ("neutered": every call does nothing) and a new
//! object adopts the id in the receiver's realm, in whatever runtime that is. A
//! closed port has no entry.
//!
//! **Across runtimes.** A message to a port of another runtime goes to the queue of
//! that port at once, because the queue is plain data, and the sender leaves a mail for the
//! task of the port. No script of another runtime runs inside a native. Between two
//! runtimes of the page, which share a thread, it is a [`crate::messaging::Mail`] with the
//! sequence number of the call; the page hands it over after the sender's task. If one of
//! the two has a thread of its own (a worker, ADR 0057 section 6), it is a [`PortMail`]:
//! for the worker it goes to the mailbox that the worker registered, for the page to the
//! hub, which wakes the page's loop. The receiver then gives the sequence number
//! ([`receive_mail_of_thread`]). Everything else is the same code for all runtimes. The
//! rules for the locks of the hub are in `hub.rs`.
//!
//! **Lifetime.** The entries are outside the JavaScript heaps, so the collectors and
//! the hub cooperate:
//!
//! - A port holds its entangled port strongly when both objects are in one heap
//!   ([`PortState::trace`]; the rule of HTML "Ports and garbage collection"). A pair
//!   that script no longer reaches is collected together, also with listeners on both
//!   ends (measured in Chromium: all four ports of two such pairs are finalized).
//! - A port object that the collector frees drops its [`PortState`]; the drop leaves
//!   the table of objects and puts the id on a list ([`PortHub::doomed`]), and the next
//!   operation of the hub removes the entry ([`PortHub::reap`]) with its queue; the
//!   partner is disentangled, wherever it is, and the ports that travel in the dropped
//!   messages are closed. When a runtime goes, its heap drops all its port objects, so
//!   the same path disentangles what they were entangled with.
//! - A port stays alive while it has a task in the event loop, and while its queue is
//!   enabled and its entangled port is not in this heap: it travels, or it is in
//!   another runtime, and could send (the spec's "must not be garbage collected while
//!   there is a message in a task queue ... and its entangled port could send"):
//!   [`Ports::trace`]. So a pair across runtimes with listeners on both ends stays until
//!   a side closes or a runtime goes, which [`MAX_PORTS`] bounds (ADR 0031 section 7).
//! - `close()` removes the entry at once. The ports of a window whose document retired
//!   close too ([`Ports::close_realm`]).
//! - A port that travels has no object, so no collector can free it.
//!   `Registry::sweep` removes the travelling entries that nothing can deliver: those
//!   that no entry with an object or a task, no window message that waits and no port in
//!   flight (`hub.rs`, "Ports in flight") reaches through the queued records. A port that
//!   travels only in the queue of a travelling port (`c.port1.postMessage(1, [c.port2])`)
//!   is removed this way. A port with a listener whose partner travels is a root of the
//!   collector; the sweep removes the unreachable partner, and the next collection frees
//!   the port (at most two collections, each followed by a sweep).
//! - A runtime makes at most [`MAX_PORTS`] live ports, wherever they are now.
//!   `new MessageChannel()` past it first forces a collection (a page that makes a
//!   channel per call in a loop, as some `setImmediate` polyfills do, has garbage
//!   entries that the collector has not freed yet; the forced collection runs at most
//!   once per [`COLLECT_EVERY`] channels), then throws a `RangeError` with a warning.
//!   A port counts for the runtime that made it, so a frame that sends ports to the top
//!   level does not use up the top level's budget.
//!
//! **Tasks.** Chromium delivers a port's messages one per task, and queues the task for
//! the next message after the listener of the last one has run (measured: a timer that
//! the handler of message 1 queues runs before message 2, also when the handler posted
//! message 3 first). `Entry::pumps` counts the queued tasks of a port
//! ([`Task::PortMessage`]) in its home runtime: at most one unless the port came back
//! to a runtime that still had a task for it. The task has no timer clamping and the
//! event loop orders it with the others by queuing time, so timers, rendering and input
//! get their turns in an endless ping-pong. The two ends of a worker differ: each message
//! has its task from its arrival on (measured; `Entry::task_for_each`).
//!
//! **Workers.** A worker and its owner have a pair of ports without `MessagePort` objects:
//! `worker_ends.rs` has their objects, their root rule and what else differs.
//!
//! **`BroadcastChannel`.** Its objects are entries of the hub without a partner:
//! `channels.rs`.
//!
//! **Queue.** Setting `onmessage` or `onmessageerror` (to any value; measured) enables
//! the queue, `start()` does too; `addEventListener` does not. A received port is not
//! enabled (measured), whatever the sender's state was.
//!
//! **Budget.** The waiting messages of the ports and of `window.postMessage` count for
//! the runtime that sent them until they are delivered or dropped ([`MessageBudget`],
//! ADR 0031 section 11): a frame's flood fills the budget of the frames, and the top
//! level's messages go on.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use swb_js::{Gc, GenericData, HostData, Object, Runtime, Tracer, Value, VmResult};

use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::event_loop::{Task, page_now};
use crate::events::TargetData;
use crate::generated as g;
use crate::generated::types::StructuredSerializeOptions;
use crate::messaging::{Mail, PageMail};
use crate::state::{WebState, state, state_mut};
use crate::structured::{Serialized, detach_transfer, serialize_for_transfer};

pub(crate) mod channels;
mod hub;
#[cfg(test)]
mod thread_tests;
pub(crate) mod worker_ends;

use hub::{COLLECT_EVERY, Content, IdBuild, MAX_PORTS, MAX_WAITING, Message, PortPlace, Pump};
pub(crate) use hub::{Charge, MessageBudget, PortHub, RuntimeTag, WAITING_OVERHEAD, WorkerReport};
pub use hub::{PortMail, PortMailbox};
use worker_ends::Role;
pub use worker_ends::WorkerPort;

// ----- What belongs to a runtime -----

/// How the mails of other runtimes reach a runtime, and how its own leave it.
#[derive(Debug)]
pub(crate) enum Post {
    /// A runtime of the page: the mails between the page's runtimes wait here until the
    /// page hands them over.
    Page(Rc<PageMail>),
    /// A runtime on a thread of its own.
    Thread(PortMailbox),
}

/// The object of a port whose home is this runtime.
#[derive(Debug)]
struct PortObject {
    object: Gc<Object>,
    realm: u32,
    role: Role,
}

impl PortObject {
    /// The object and the realm of a `MessagePort`.
    fn port(object: Gc<Object>, realm: u32) -> PortObject {
        PortObject {
            object,
            realm,
            role: Role::Port,
        }
    }
}

/// The id in a [`PortMail`] that is no port: the databases have events for the runtime
/// (`indexed_db.rs`). The ids of ports begin with 1.
const DATABASES: u64 = 0;

/// The port objects and the budget of one runtime.
#[derive(Debug)]
pub(crate) struct Ports {
    hub: Arc<PortHub>,
    tag: RuntimeTag,
    /// The objects of the ports whose home is this runtime, with their realms. The only
    /// way from an id to an object. An object that the collector frees leaves it.
    objects: RefCell<HashMap<u64, PortObject, IdBuild>>,
    budget: Arc<MessageBudget>,
    /// The queue of the page's mails; `None` in a runtime on a thread of its own.
    page_mail: Option<Rc<PageMail>>,
    /// The number of the task that this runtime runs, among the tasks of all runtimes of
    /// the page ([`PortHub::start_task`]).
    task: Cell<u64>,
    /// True after the warning about the port limit, until a channel fits again.
    warned: Cell<bool>,
    /// Channels made since the collection that the limit forced.
    since_collect: Cell<usize>,
}

impl Default for Ports {
    fn default() -> Ports {
        Ports::new(
            Arc::default(),
            MessageBudget::default(),
            Post::Page(Rc::default()),
        )
    }
}

impl Ports {
    /// The ports of a new runtime of the page of `hub`.
    pub(crate) fn new(hub: Arc<PortHub>, budget: MessageBudget, post: Post) -> Ports {
        let tag = hub.new_tag();
        let page_mail = match post {
            Post::Page(mail) => Some(mail),
            Post::Thread(mailbox) => {
                hub.register_mailbox(tag, mailbox);
                None
            }
        };
        Ports {
            hub,
            tag,
            objects: RefCell::default(),
            budget: Arc::new(budget),
            page_mail,
            task: Cell::new(0),
            warned: Cell::new(false),
            since_collect: Cell::new(0),
        }
    }

    /// The tag of this runtime in the hub.
    pub(crate) fn tag(&self) -> RuntimeTag {
        self.tag
    }

    /// The function that wakes this runtime, from any thread, for the events of the
    /// databases ([`receive_mail_of_thread`]).
    pub(crate) fn database_wake(&self) -> swb_idb::Wake {
        let mail = PortMail {
            home: self.tag,
            id: DATABASES,
            due: 0.0,
        };
        let mailbox = self.hub.mailbox_of(self.tag);
        let hub = Arc::downgrade(&self.hub);
        Arc::new(move || match &mailbox {
            Some(mailbox) => mailbox.deliver(mail),
            None => {
                if let Some(hub) = hub.upgrade() {
                    hub.mail_to_page(mail);
                }
            }
        })
    }

    /// The hub of the page.
    pub(crate) fn hub(&self) -> &Arc<PortHub> {
        &self.hub
    }

    /// The queue of the page's mails, in a runtime of the page.
    pub(crate) fn page_mail(&self) -> Option<&PageMail> {
        self.page_mail.as_deref()
    }

    /// True if the page has a mail to hand over: a runtime of the page ends its slice. A
    /// runtime on a thread of its own has no page that takes mails.
    #[inline]
    pub(crate) fn page_has_mail(&self) -> bool {
        self.page_mail
            .as_ref()
            .is_some_and(|mail| mail.waiting() || self.hub.has_page_mail())
    }

    /// A task of this runtime starts.
    #[inline]
    pub(crate) fn start_task(&self) {
        self.task.set(self.hub.start_task());
    }

    /// Counts a message of `bytes` that this runtime is about to leave waiting; `None`
    /// if the budget is full (the caller drops the message).
    pub(crate) fn admit(&self, bytes: usize) -> Option<Charge> {
        self.admit_as(bytes, "message")
    }

    /// [`Ports::admit`] for something else that waits in the same budget (a `storage`
    /// event); `what` names it in the warning.
    pub(crate) fn admit_as(&self, bytes: usize, what: &str) -> Option<Charge> {
        self.budget
            .admit(bytes.saturating_add(WAITING_OVERHEAD), what)
    }

    /// Reports the port objects that the collector must keep (see the module comment).
    /// Nothing is borrowed while the heap allocates, so a failed borrow cannot happen; it
    /// would only hide roots. The registry is locked and not tried: another thread can
    /// have it, and then a failed try would hide roots.
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        let Ok(objects) = self.objects.try_borrow() else {
            return;
        };
        if objects.is_empty() {
            return;
        }
        let registry = self.hub.registry();
        for (id, PortObject { object, role, .. }) in objects.iter() {
            let Some(entry) = registry.entries.get(id) else {
                continue;
            };
            let partner_elsewhere = || {
                entry
                    .partner
                    .and_then(|id| registry.entries.get(&id))
                    .is_some_and(|partner| partner.home != Some(self.tag))
            };
            // A `BroadcastChannel` has no partner: other documents can always reach it.
            let reached = || matches!(role, Role::Broadcast { .. }) || partner_elsewhere();
            if entry.pumps > 0 || (role.is_root(entry, tracer) && reached()) {
                tracer.object(*object);
            }
        }
    }

    /// True if a `MessagePort` of this runtime can still get or send a message, because its
    /// partner is open, or if a `BroadcastChannel` is open. A worker that nobody can reach
    /// stays for it.
    pub(crate) fn has_open_port(&self) -> bool {
        let objects = self.objects.borrow();
        let registry = self.hub.registry();
        objects.iter().any(|(id, object)| {
            let Some(entry) = registry.entries.get(id) else {
                return false;
            };
            match object.role {
                Role::Port => entry.partner.is_some(),
                Role::Broadcast { .. } => true,
                Role::Outside { .. } | Role::Inside => false,
            }
        })
    }

    /// The number of live ports of the page (entries).
    pub(crate) fn live(&self) -> usize {
        self.hub.live()
    }

    /// The number of messages that this runtime sent and that wait.
    pub(crate) fn waiting(&self) -> usize {
        self.budget.waiting()
    }

    /// The bytes of the messages that this runtime sent and that wait.
    pub(crate) fn waiting_bytes(&self) -> u64 {
        self.budget.waiting_bytes()
    }

    /// The window of `realm` lost its document: its ports close, wherever their partners
    /// are, with what waits in their queues.
    pub(crate) fn close_realm(&self, realm: u32) {
        let mut objects = self.objects.borrow_mut();
        let ids: Vec<u64> = objects
            .iter()
            .filter(|(_, object)| object.realm == realm)
            .map(|(&id, _)| id)
            .collect();
        if ids.is_empty() {
            return;
        }
        for id in &ids {
            objects.remove(id);
        }
        drop(objects);
        self.hub.doom(&ids);
    }

    /// The scripts of the runtime stopped: its ports close, wherever their partners are,
    /// with what waits in their queues.
    pub(crate) fn close_all(&self) {
        let ids: Vec<u64> = self
            .objects
            .borrow_mut()
            .drain()
            .map(|(id, _)| id)
            .collect();
        self.hub.doom(&ids);
        self.hub.reap();
    }
}

impl Drop for Ports {
    /// The last port object of the runtime is gone, and its id is on the list of the hub;
    /// the end of a worker's own port goes here. The page settles the hub itself when one
    /// of its runtimes goes.
    fn drop(&mut self) {
        if self.page_mail.is_none() {
            let left: Vec<u64> = self.objects.get_mut().keys().copied().collect();
            self.hub.doom(&left);
            self.hub.remove_mailbox(self.tag);
            self.hub.reap();
        }
    }
}

/// A record that owns the ports that it carries: when it goes, they close, unless a realm
/// adopted them all ([`OwnedRecord::forget_ports`]). So no path from the sender to the
/// delivery can leave a port in flight.
#[derive(Debug)]
pub(crate) struct OwnedRecord {
    record: Serialized,
    /// `None` for a record without ports.
    hub: Option<Arc<PortHub>>,
}

impl OwnedRecord {
    pub(crate) fn new(hub: &Arc<PortHub>, record: Serialized) -> OwnedRecord {
        OwnedRecord {
            hub: (!record.ports().is_empty()).then(|| Arc::clone(hub)),
            record,
        }
    }

    /// A realm adopted the ports.
    pub(crate) fn forget_ports(&mut self) {
        self.record.forget_ports();
    }
}

impl std::ops::Deref for OwnedRecord {
    type Target = Serialized;

    fn deref(&self) -> &Serialized {
        &self.record
    }
}

impl Drop for OwnedRecord {
    fn drop(&mut self) {
        if let Some(hub) = &self.hub {
            hub.doom(self.record.ports());
        }
    }
}

/// The state of a `MessagePort` object, in the data of its event target.
pub(crate) struct PortState {
    id: u64,
    ports: Rc<Ports>,
    /// True after a transfer: the object is neutered and the id belongs to
    /// the object that adopts it.
    detached: Cell<bool>,
}

impl fmt::Debug for PortState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PortState")
            .field("id", &self.id)
            .field("detached", &self.detached.get())
            .finish_non_exhaustive()
    }
}

impl PortState {
    /// The state of an object for the port `id`.
    pub(crate) fn new(id: u64, ports: &Rc<Ports>) -> PortState {
        PortState {
            id,
            ports: Rc::clone(ports),
            detached: Cell::new(false),
        }
    }

    /// The id of the port.
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    /// A port holds its entangled port if that is in this heap (module comment,
    /// "Lifetime").
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        if self.detached.get() {
            return;
        }
        let Ok(objects) = self.ports.objects.try_borrow() else {
            return;
        };
        let partner = {
            let registry = self.ports.hub.registry();
            registry.entries.get(&self.id).and_then(|e| e.partner)
        };
        if let Some(partner) = partner.and_then(|id| objects.get(&id)) {
            tracer.object(partner.object);
        }
    }
}

impl Drop for PortState {
    fn drop(&mut self) {
        if !self.detached.get() {
            // The table is not borrowed while the collector runs.
            if let Ok(mut objects) = self.ports.objects.try_borrow_mut() {
                objects.remove(&self.id);
            }
            self.ports.hub.doom(&[self.id]);
        }
    }
}

/// What the object of a port says about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PortInfo {
    pub(crate) id: u64,
    /// True after a transfer.
    pub(crate) detached: bool,
}

/// The id of `object` if it is a `MessagePort`.
pub(crate) fn port_info(rt: &Runtime, object: Gc<Object>) -> Option<PortInfo> {
    let (_, HostData::Generic(handle)) = rt.host_object(object.into())? else {
        return None;
    };
    let data = rt.heap().generic::<TargetData>(handle).ok()?;
    let port = data.port.as_ref()?;
    Some(PortInfo {
        id: port.id,
        detached: port.detached.get(),
    })
}

pub(crate) fn ports_of(rt: &Runtime) -> VmResult<Rc<Ports>> {
    Ok(Rc::clone(&state(rt)?.ports))
}

/// A new `MessagePort` object for `id` in `realm`.
fn new_port_object(
    rt: &mut Runtime,
    ports: &Rc<Ports>,
    realm: u32,
    id: u64,
) -> VmResult<Gc<Object>> {
    let mut data = TargetData::default();
    data.port = Some(Box::new(PortState::new(id, ports)));
    let data = rt.alloc_host_data(data)?;
    rt.new_host_object(realm, g::MESSAGE_PORT, data)
}

/// Queues the task `pump` of a port in its home. A home that is another runtime gets it
/// as a mail: from the page between tasks, or from another thread.
fn queue_pump(rt: &mut Runtime, ports: &Ports, pump: Option<Pump>) -> VmResult<()> {
    let Some(Pump { id, home, mailbox }) = pump else {
        return Ok(());
    };
    let now = page_now(rt);
    if home == ports.tag {
        let several = rt.host_flag();
        let state = state_mut(rt)?;
        let seq = state.event_loop.tasks.take_seq();
        let document = if several {
            document_of_port(state, ports, id)
        } else {
            state.doc.key
        };
        state
            .event_loop
            .tasks
            .push_for(document, now, seq, Task::PortMessage(id));
        return Ok(());
    }
    let mail = PortMail { home, id, due: now };
    match (mailbox, &ports.page_mail) {
        (Some(mailbox), _) => mailbox.deliver(mail),
        (None, Some(page)) => {
            let seq = state_mut(rt)?.event_loop.tasks.take_seq();
            page.push(Mail::port(home, id, now, seq));
        }
        (None, None) => ports.hub.mail_to_page(mail),
    }
    Ok(())
}

/// The document of the realm of the port `id`: its tasks run there, whichever document
/// sent the message (measured: a frame that goes after its message does not take the
/// message with it, case `port-sender-removed-same`).
fn document_of_port(state: &WebState, ports: &Ports, id: u64) -> crate::state::DocKey {
    let realm = ports.objects.borrow().get(&id).map(|object| object.realm);
    realm.map_or(state.doc.key, |realm| {
        crate::state::document_of_realm(state, realm)
    })
}

/// The task of the port `id` that another runtime asked for: it runs at its place in
/// the order of the page. A port that has moved or closed since has no object here.
pub(crate) fn receive_pump(rt: &mut Runtime, id: u64, due: f64, seq: u64) -> VmResult<()> {
    let state = state_mut(rt)?;
    let ports = Rc::clone(&state.ports);
    if !ports.objects.borrow().contains_key(&id) {
        return Ok(());
    }
    let document = document_of_port(state, &ports, id);
    state
        .event_loop
        .tasks
        .push_for(document, due, seq, Task::PortMessage(id));
    Ok(())
}

/// Takes a mail of another thread: the task of its port gets the next sequence number, and
/// the time of the sender, or now if this runtime is past it, so that the messages of
/// different threads run in the order of their arrival.
pub(crate) fn receive_mail_of_thread(rt: &mut Runtime, mail: PortMail) -> VmResult<()> {
    let due = mail.due.max(page_now(rt));
    let state = state_mut(rt)?;
    if state.ports.tag != mail.home {
        return Ok(());
    }
    if mail.id == DATABASES {
        return crate::indexed_db::woken(rt);
    }
    let seq = state.event_loop.tasks.take_seq();
    receive_pump(rt, mail.id, due, seq)
}

// ----- MessageChannel -----

/// The data of a `MessageChannel`.
struct ChannelData {
    port1: Gc<Object>,
    port2: Gc<Object>,
}

impl GenericData for ChannelData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.port1);
        tracer.object(self.port2);
    }

    fn heap_size(&self) -> usize {
        0
    }
}

/// Makes room for `N` more ports of an object `what`: at the limit, forces a collection
/// (rarely) and counts again. The places of the ports.
fn make_room<const N: usize>(
    cx: &mut Cx<'_>,
    ports: &Rc<Ports>,
    what: &str,
) -> b::Result<[PortPlace; N]> {
    let hub = &ports.hub;
    hub.reap();
    let since_collect = ports.since_collect.get() + 1;
    ports.since_collect.set(since_collect);
    // A full queue of waiting messages also asks for a collection and a
    // sweep (garbage may hold the budget), but does not stop the
    // channel. This is only a hint: the places are taken below, in one step.
    let full = |budget: &MessageBudget| {
        budget.ports() + N > MAX_PORTS || budget.waiting() + N > MAX_WAITING
    };
    let force = {
        let mut registry = hub.registry();
        registry.sweep_if_due();
        let force = full(&ports.budget) && since_collect >= COLLECT_EVERY;
        if force {
            ports.since_collect.set(0);
            registry.sweep();
        }
        force
    };
    if force {
        // The sweep before the collection lets a port that only a travelling
        // partner kept alive (`Ports::trace`) go in this collection.
        cx.rt.collect();
        hub.reap();
        hub.registry().sweep();
    }
    if let Some(places) = ports.budget.admit_ports() {
        ports.warned.set(false);
        return Ok(places);
    }
    if !ports.warned.replace(true) {
        let live = ports.budget.ports();
        log::warn!("{what}: {live} message ports are live; no further one is made");
    }
    Err(Exception::range_error(format!(
        "Too many message ports ({MAX_PORTS})."
    )))
}

impl g::message_channel::MessageChannelImpl for WebState {
    fn constructor(cx: &mut Cx<'_>) -> b::Result<Gc<Object>> {
        let ports = ports_of(cx.rt)?;
        let places = make_room(cx, &ports, "MessageChannel")?;
        let realm = cx.realm();
        let (first, second) = {
            let mut registry = ports.hub.registry();
            (registry.fresh_id(), registry.fresh_id())
        };
        // The objects are in the scope of the call until the channel holds
        // them; the entries come last, with no allocation after them.
        let port1 = new_port_object(cx.rt, &ports, realm, first)?;
        let port2 = new_port_object(cx.rt, &ports, realm, second)?;
        let data = cx.rt.alloc_host_data(ChannelData { port1, port2 })?;
        let channel = cx.new_instance::<WebState>(data)?;
        ports
            .hub
            .registry()
            .insert_pair(first, second, ports.tag, places);
        let mut objects = ports.objects.borrow_mut();
        objects.insert(first, PortObject::port(port1, realm));
        objects.insert(second, PortObject::port(port2, realm));
        Ok(channel)
    }

    fn port1(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        Ok(channel(cx.rt, this)?.0)
    }

    fn port2(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        Ok(channel(cx.rt, this)?.1)
    }
}

/// The two ports of the channel `this`.
fn channel(rt: &Runtime, this: Platform) -> b::Result<(Gc<Object>, Gc<Object>)> {
    let data = b::glue::generic_data::<ChannelData>(rt, this)?;
    Ok((data.port1, data.port2))
}

// ----- MessagePort -----

impl g::message_port::MessagePortImpl for WebState {
    fn post_message_1(
        cx: &mut Cx<'_>,
        this: Platform,
        message: Value,
        transfer: Vec<Gc<Object>>,
    ) -> b::Result<()> {
        post(cx, this, message, &transfer)
    }

    fn post_message_2(
        cx: &mut Cx<'_>,
        this: Platform,
        message: Value,
        options: StructuredSerializeOptions,
    ) -> b::Result<()> {
        post(cx, this, message, &options.transfer)
    }

    fn start(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        Ok(enable(cx.rt, this.object)?)
    }

    fn close(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        let Some(info) = port_info(cx.rt, this.object) else {
            return Err(b::glue::illegal_invocation());
        };
        if !info.detached {
            let ports = ports_of(cx.rt)?;
            ports.hub.reap();
            {
                let mut registry = ports.hub.registry();
                if registry.entries.contains_key(&info.id) {
                    registry.remove(info.id);
                    // The partner may travel with nothing else to reach it.
                    registry.churn += 1;
                    registry.sweep_if_due();
                }
            }
            ports.objects.borrow_mut().remove(&info.id);
        }
        Ok(())
    }
}

/// `postMessage()` of a port (HTML "message port post message steps"). A
/// closed or neutered port does nothing, not even the checks (measured; see
/// `Registry::post_does_nothing`). A port whose partner is closed may still serialize
/// and transfer, and the message is dropped. The message counts for the sender until it
/// is delivered or dropped.
fn post(cx: &mut Cx<'_>, this: Platform, message: Value, transfer: &[Gc<Object>]) -> b::Result<()> {
    let Some(info) = port_info(cx.rt, this.object) else {
        return Err(b::glue::illegal_invocation());
    };
    let ports = ports_of(cx.rt)?;
    ports.hub.reap();
    if info.detached {
        return Ok(());
    }
    let nothing = {
        let registry = ports.hub.registry();
        registry.post_does_nothing(info.id, ports.task.get())
    };
    if nothing {
        return Ok(());
    }
    let record = serialize_for_transfer(cx.rt, message, transfer, Some(this.object))?;
    send(cx.rt, &ports, info.id, record, transfer)
}

/// The second half of `postMessage()` of the port `from`: the record of the message goes to
/// the queue of the partner, and the transfer list detaches. Without a partner only the
/// list detaches; with a full budget nothing happens.
pub(crate) fn send(
    rt: &mut Runtime,
    ports: &Ports,
    from: u64,
    record: Serialized,
    transfer: &[Gc<Object>],
) -> b::Result<()> {
    ports.hub.reap();
    let Some(charge) = ports.admit(record.message_bytes()) else {
        return Ok(());
    };
    // A failure here drops the charge: the message does not wait. After it the ports are
    // in flight until `route`, and nothing between can fail.
    detach_transfer(rt, transfer)?;
    let (target, pump) = {
        let mut registry = ports.hub.registry();
        let target = registry.route(from, Message::new(record, charge));
        (target, target.and_then(|id| registry.want_pump(id)))
    };
    log::trace!("postMessage: port {from} to {target:?}");
    Ok(queue_pump(rt, ports, pump)?)
}

/// Enables the queue of the port `object` (`start()`, a set `onmessage`)
/// and queues the task for its waiting messages. A neutered or closed port
/// does nothing.
pub(crate) fn enable(rt: &mut Runtime, object: Gc<Object>) -> VmResult<()> {
    let Some(info) = port_info(rt, object) else {
        return Ok(());
    };
    if info.detached {
        return Ok(());
    }
    enable_id(rt, info.id)
}

/// [`enable`] for the port `id` of this runtime.
fn enable_id(rt: &mut Runtime, id: u64) -> VmResult<()> {
    let ports = ports_of(rt)?;
    ports.hub.reap();
    if let Some(entry) = ports.hub.registry().entries.get_mut(&id) {
        entry.enabled = true;
    }
    loop {
        // The end of a worker wants a task for each message.
        let pump = ports.hub.registry().want_pump(id);
        if pump.is_none() {
            return Ok(());
        }
        queue_pump(rt, &ports, pump)?;
    }
}

/// The setter of `onmessage` or `onmessageerror` on a `MessagePort`: the
/// first assignment of either enables the queue, whatever the value
/// (measured in Chromium 148: `null` and `5` enable it too).
pub(crate) fn handler_assigned(rt: &mut Runtime, target: Gc<Object>, attr: &str) -> VmResult<()> {
    if matches!(attr, "onmessage" | "onmessageerror") && port_info(rt, target).is_some() {
        enable(rt, target)?;
    }
    Ok(())
}

// ----- Transfer -----

/// HTML "transfer steps" of `MessagePort` in the sender: the objects of
/// `ports` are neutered, and their entries wait for the object that
/// adopts them. A task of the port that is still queued finds no object and
/// does nothing. A closed port has no entry and stays closed.
pub(crate) fn detach_ports(rt: &mut Runtime, list: &[Gc<Object>]) -> VmResult<()> {
    let ports = ports_of(rt)?;
    for &object in list {
        let Some(info) = port_info(rt, object) else {
            continue;
        };
        if let Some((_, HostData::Generic(handle))) = rt.host_object(object.into())
            && let Ok(data) = rt.heap().generic::<TargetData>(handle)
            && let Some(port) = &data.port
        {
            port.detached.set(true);
        }
        ports.objects.borrow_mut().remove(&info.id);
        ports.hub.registry().detach(info.id);
    }
    Ok(())
}

/// HTML "transfer-receiving steps": a new object in `realm` adopts the
/// port `id` (queue not enabled). If the port was closed in the meantime
/// the object is a closed port.
pub(crate) fn adopt(rt: &mut Runtime, realm: u32, id: u64) -> VmResult<Gc<Object>> {
    let ports = ports_of(rt)?;
    ports.hub.reap();
    let object = new_port_object(rt, &ports, realm, id)?;
    // A mail for the port can come from now on; this thread takes it later.
    let open = ports.hub.registry().adopt(id, ports.tag);
    if open {
        ports
            .objects
            .borrow_mut()
            .insert(id, PortObject::port(object, realm));
    }
    Ok(object)
}

/// Closes the ports `ids` of a record that is not delivered (a message that
/// was dropped, a failed clone). A port that is already adopted is left.
pub(crate) fn release_ports(rt: &Runtime, ids: &[u64]) {
    let Ok(ports) = ports_of(rt) else {
        return;
    };
    ports.hub.reap();
    ports.hub.registry().close_travelling(ids);
}

// ----- Delivery -----

/// The task of a port ([`Task::PortMessage`]): fires `message` for the next
/// waiting message, then queues the task for the one after it. The report of a worker
/// fires `error` at its `Worker`.
pub(crate) fn deliver(rt: &mut Runtime, id: u64) -> VmResult<()> {
    let ports = ports_of(rt)?;
    ports.hub.reap();
    let object = ports.objects.borrow().get(&id).map(|o| (o.object, o.realm));
    let Some((object, realm)) = object else {
        return Ok(());
    };
    // This task can be all that held the object of a worker's end, and the message allocates
    // before its listener runs.
    b::keep(rt, Value::Object(object));
    let next = ports.hub.registry().take_message(id, ports.tag);
    let result = match next {
        Some(Message {
            content,
            mut charge,
        }) => {
            charge.settle();
            match content {
                Content::Record(record) => {
                    fire(rt, object, realm, OwnedRecord::new(&ports.hub, record))
                }
                Content::Broadcast(broadcast) => {
                    let received = crate::messaging::receive_message(rt, realm, &broadcast.record)?;
                    let origin = broadcast.origin.clone();
                    crate::messaging::fire_message(rt, object, received, origin, None)
                }
                Content::Report(report) => crate::workers::fire_report(rt, object, report),
            }
        }
        None => Ok(()),
    };
    let pump = {
        let mut registry = ports.hub.registry();
        registry.end_pump(id, ports.tag);
        // After an error no task is queued, so none is counted.
        result.is_ok().then(|| registry.want_pump(id)).flatten()
    };
    result?;
    queue_pump(rt, &ports, pump)
}

/// Fires `message` (or `messageerror`) at `object`: the port, the `Worker` or the global
/// object of a worker.
fn fire(rt: &mut Runtime, object: Gc<Object>, realm: u32, mut record: OwnedRecord) -> VmResult<()> {
    let received = crate::messaging::receive_message(rt, realm, &record)?;
    if received.kind == "message" {
        record.forget_ports();
    }
    // HTML "message port post message steps": if the data cannot be deserialized, the
    // ports close, also those that it adopted before that.
    drop(record);
    crate::messaging::fire_message(rt, object, received, String::new(), None)
}
