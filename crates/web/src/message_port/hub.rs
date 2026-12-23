//! The plain data of the message ports (ADR 0031 sections 7 and 11, ADR 0057 section 5):
//! the limits, the byte budget of the waiting messages ([`MessageBudget`], [`Charge`]),
//! the entries of the ports and their queues ([`Registry`]) and the hub that the runtimes
//! of a page share ([`PortHub`]). Nothing here holds a `Runtime` or an object; `super` has
//! the port objects and the natives.
//!
//! **Threads.** The hub is shared by the page's thread and the threads of its workers.
//! The rules for its locks, which the compiler does not check:
//!
//! - No code holds a lock of the hub while it calls a script, allocates in a script heap,
//!   charges steps or runs the time check, or takes a second lock (the two locks here
//!   too, and those of a mailbox or of the page's wake function). A native copies what it
//!   needs. The collector takes the lock of the registry (`Ports::trace`), so a collection
//!   under the lock would never end.
//! - What is dropped under the lock (a message with its charge, a port entry with its
//!   place in the budget) touches only atomic counters. A [`crate::messaging::Posted`]
//!   dooms ports in its drop, so it is never in the registry.
//! - A poisoned lock is used as it is: the data has no state that a panic in the middle
//!   can break for another thread.
//!
//! **Ports in flight.** A port has a home, or a place in a queue (of a port, or of a
//! window: `Registry::window_ports`), or it is in `Registry::in_flight`. It changes from
//! one to the next in one locked step, so at no moment can a sweep of another thread take
//! a port that is on its way. It enters `in_flight` when it is detached from its runtime
//! and when its message is taken out of a queue for the delivery. It leaves when its
//! message comes into a queue, when a runtime adopts it, and when it is closed. The holder
//! of a record in flight must bring its ports to one of these ends: see
//! [`super::OwnedRecord`].

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use super::channels::{Broadcast, BroadcastGroup, ChannelKey, Channels};
use crate::page_budget::{ByteCount, take};
use crate::structured::Serialized;
use crate::worker_global::WorkerError;

/// The most live ports that one runtime has made.
pub(crate) const MAX_PORTS: usize = 65_536;

/// The most waiting messages that one runtime has sent (ports and window together).
pub(crate) const MAX_WAITING: usize = 65_536;

/// The most bytes of serialized messages that wait (256 MiB): for the top level's
/// runtime, for the runtimes of the page's frames together, and for its workers together.
pub(crate) const MAX_BYTES: usize = 256 << 20;

/// What the budget counts for a waiting message besides its record: the message, its
/// origin text, its task and their table entries (measured: about 430 bytes). So messages
/// without a payload also reach [`MAX_BYTES`].
pub(crate) const WAITING_OVERHEAD: usize = 512;

/// At the port limit, a collection is forced after this many new channels
/// since the last forced one.
pub(super) const COLLECT_EVERY: usize = 1024;

/// The tag of a runtime in its page's hub. It means nothing outside the hub.
pub(crate) type RuntimeTag = u32;

/// A hasher for the ids of ports, which are consecutive numbers: one multiplication
/// that spreads them over the bits that the table looks at.
#[derive(Debug, Default)]
pub(crate) struct IdHasher(u64);

impl Hasher for IdHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = value.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

pub(super) type IdBuild = BuildHasherDefault<IdHasher>;

// ----- The budget -----

/// What one runtime has sent or made and what is still there: the messages that wait
/// (with the `storage` events that it wrote, `storage_events.rs`) and the live ports. The
/// counts live as long as something counts in them, which can be longer than the runtime:
/// a message that waits in another runtime stays counted until it is delivered or dropped,
/// on whatever thread.
#[derive(Debug, Default)]
pub(crate) struct MessageBudget {
    /// The messages that wait, in units of [`ONE_MESSAGE`], plus their bytes: one number,
    /// because each message changes both.
    waiting: AtomicU64,
    /// The count of the page that the bytes are in too. Each message gives back what it
    /// took ([`Charge`]), so the drop of the budget has nothing to give back.
    page: ByteCount,
    /// True after the warning about a full queue, until nothing waits.
    warned: AtomicBool,
    /// The live ports that this runtime made.
    ports: AtomicU64,
}

/// One message in [`MessageBudget::waiting`]: above the bytes, which are at most
/// [`MAX_BYTES`].
const ONE_MESSAGE: u64 = 1 << 32;

const _: () = assert!((MAX_BYTES as u64) < ONE_MESSAGE);

impl MessageBudget {
    /// A budget whose bytes count in `page`, the count of a group of runtimes.
    pub(crate) fn in_page(page: &ByteCount) -> MessageBudget {
        MessageBudget {
            page: Arc::clone(page),
            ..MessageBudget::default()
        }
    }

    /// Counts a message of `bytes` that is about to wait; `what` names it in the warning.
    /// `None` (with one warning per full queue) if a bound is reached: the caller drops
    /// the message.
    pub(crate) fn admit(self: &Arc<Self>, bytes: usize, what: &str) -> Option<Charge> {
        let bytes = bytes as u64;
        // The bytes of the page first: `waiting` then never counts a message that is
        // refused, and `release` sees the last one that waits.
        if take(&self.page, bytes, MAX_BYTES as u64) {
            // The bytes of this runtime are at most those of the page, which fit.
            let end = MAX_WAITING as u64 * ONE_MESSAGE;
            let counted =
                self.waiting
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |waiting| {
                        (waiting < end).then(|| waiting + ONE_MESSAGE + bytes)
                    });
            if counted.is_ok() {
                return Some(Charge {
                    budget: Arc::clone(self),
                    bytes,
                    settled: false,
                });
            }
            self.page.fetch_sub(bytes, Ordering::Relaxed);
        }
        if !self.warned.swap(true, Ordering::Relaxed) {
            log::warn!(
                "{} messages ({} bytes) wait; further {what}s are dropped until none waits",
                self.waiting(),
                self.waiting_bytes()
            );
        }
        None
    }

    /// Counts a message that no longer waits.
    fn release(&self, bytes: u64) {
        let one = ONE_MESSAGE + bytes;
        let before = self.waiting.fetch_sub(one, Ordering::Relaxed);
        self.page.fetch_sub(bytes, Ordering::Relaxed);
        if before == one {
            self.warned.store(false, Ordering::Relaxed);
        }
    }

    /// The messages that this runtime sent and that wait.
    pub(crate) fn waiting(&self) -> usize {
        (self.waiting.load(Ordering::Relaxed) / ONE_MESSAGE) as usize
    }

    /// Their bytes.
    pub(super) fn waiting_bytes(&self) -> u64 {
        self.waiting.load(Ordering::Relaxed) % ONE_MESSAGE
    }

    /// The live ports that this runtime made.
    pub(super) fn ports(&self) -> usize {
        self.ports.load(Ordering::Relaxed) as usize
    }

    /// Counts `N` new ports: the two of a new `MessageChannel`, or a `BroadcastChannel`.
    /// `None` at the limit of [`MAX_PORTS`].
    pub(super) fn admit_ports<const N: usize>(self: &Arc<Self>) -> Option<[PortPlace; N]> {
        take(&self.ports, N as u64, MAX_PORTS as u64)
            .then(|| std::array::from_fn(|_| PortPlace(Arc::clone(self))))
    }
}

/// What one message holds in the budget of its sender. Its drop gives it back, so that
/// no path can leave it counted.
#[derive(Debug)]
pub(crate) struct Charge {
    budget: Arc<MessageBudget>,
    bytes: u64,
    settled: bool,
}

impl Charge {
    /// The message no longer waits.
    pub(crate) fn settle(&mut self) {
        if !self.settled {
            self.settled = true;
            self.budget.release(self.bytes);
        }
    }
}

impl Drop for Charge {
    fn drop(&mut self) {
        self.settle();
    }
}

/// The place of one port in the budget of the runtime that made it. Its drop gives it
/// back.
#[derive(Debug)]
pub(super) struct PortPlace(Arc<MessageBudget>);

impl Drop for PortPlace {
    fn drop(&mut self) {
        self.0.ports.fetch_sub(1, Ordering::Relaxed);
    }
}

// ----- Port mails -----

/// The port `id` of the runtime `home` has a message: the runtime queues the task of the
/// port ([`crate::ScriptRuntime::receive_port_mail`]). Plain data for a runtime on another
/// thread, in both directions. The message itself waits in the queue of the port. The
/// receiver gives the sequence number when it takes the mail, so the messages of one
/// sender arrive in their order, and those of different threads in the order of their
/// arrival. If the port has left the runtime in the meantime, the mail does nothing: the
/// runtime that adopts the port asks for a new one when it starts it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PortMail {
    pub(crate) home: RuntimeTag,
    pub(crate) id: u64,
    /// The page time of the call that sent the message.
    pub(crate) due: f64,
}

impl PortMail {
    /// The tag of the runtime that it is for ([`crate::ScriptRuntime::mail_tag`]).
    pub fn home(&self) -> u32 {
        self.home
    }

    /// The page time of the call that sent the message.
    pub fn due(&self) -> f64 {
        self.due
    }
}

/// Where the port mails for a runtime on a thread of its own go. The function is called
/// on the thread of the sender, with no lock of the hub held.
#[derive(Clone)]
pub struct PortMailbox(Arc<dyn Fn(PortMail) + Send + Sync>);

impl PortMailbox {
    /// A mailbox that `deliver` fills. It must not call a script.
    pub fn new(deliver: impl Fn(PortMail) + Send + Sync + 'static) -> PortMailbox {
        PortMailbox(Arc::new(deliver))
    }

    /// Puts `mail` into the mailbox.
    pub(crate) fn deliver(&self, mail: PortMail) {
        (self.0)(mail);
    }
}

impl fmt::Debug for PortMailbox {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PortMailbox")
    }
}

/// The task that a port with a message wants ([`Registry::want_pump`]).
#[derive(Debug)]
pub(super) struct Pump {
    pub(super) id: u64,
    pub(super) home: RuntimeTag,
    /// The mailbox of the home; `None` for a runtime of the page.
    pub(super) mailbox: Option<PortMailbox>,
}

// ----- The hub -----

/// What waits in the queue of a port.
#[derive(Debug)]
pub(super) enum Content {
    /// A message of `postMessage()`.
    Record(Serialized),
    /// What a worker tells its owner. It goes through the pair of ports between the two
    /// (`worker_ends.rs`), so it keeps its place among the messages of the worker.
    Report(WorkerReport),
    /// A message of a `BroadcastChannel`, which its receivers share (`channels.rs`).
    Broadcast(Arc<Broadcast>),
}

/// What the owner of a worker gets besides messages (ADR 0057 section 7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum WorkerReport {
    /// An exception that the worker did not handle.
    Error(WorkerError),
    /// The script of the worker did not come, or the worker ended at a limit: an `error`
    /// event without details.
    Failed,
}

impl WorkerReport {
    /// The bytes that the report holds while it waits.
    pub(super) fn bytes(&self) -> usize {
        match self {
            WorkerReport::Error(error) => error.message.len() + error.filename.len(),
            WorkerReport::Failed => 0,
        }
    }
}

/// A message or a report that waits in the queue of a port.
#[derive(Debug)]
pub(super) struct Message {
    pub(super) content: Content,
    pub(super) charge: Charge,
}

impl Message {
    pub(super) fn new(record: Serialized, charge: Charge) -> Message {
        Message {
            content: Content::Record(record),
            charge,
        }
    }

    /// The ids of the ports that it carries.
    pub(super) fn ports(&self) -> &[u64] {
        match &self.content {
            Content::Record(record) => record.ports(),
            Content::Report(_) | Content::Broadcast(_) => &[],
        }
    }
}

/// A port of the hub. See the module comment.
#[derive(Debug)]
pub(super) struct Entry {
    /// The runtime that holds the port object, or `None` while the port travels.
    pub(super) home: Option<RuntimeTag>,
    /// The entangled port, if it is not closed.
    pub(super) partner: Option<u64>,
    pub(super) queue: VecDeque<Message>,
    /// HTML "port message queue" enabled.
    pub(super) enabled: bool,
    /// True for the two ends of a worker: each message has its task from its arrival on. A
    /// `MessagePort` gets the task of the next message after the listener of the last one
    /// (measured, case `each-message-is-a-task` of `tools/probes/workers-thread.json`, and
    /// the module comment of `super`, "Tasks").
    pub(super) task_for_each: bool,
    /// The tasks of this port in the event loop of its home ([`Task::PortMessage`]), with
    /// those that a mail on its way will queue.
    pub(super) pumps: u32,
    /// The number of the task that had started last when the partner closed
    /// ([`Registry::task`]).
    pub(super) partner_closed_in: u64,
    /// The key and the name of a `BroadcastChannel`, which has no partner.
    pub(super) channel: Option<Arc<ChannelKey>>,
    /// The place in the budget of the runtime that made the port. Held for its drop.
    pub(super) _place: PortPlace,
}

impl Entry {
    /// A new port of the runtime `home`.
    pub(super) fn new(home: RuntimeTag, partner: Option<u64>, place: PortPlace) -> Entry {
        Entry {
            home: Some(home),
            partner,
            queue: VecDeque::new(),
            enabled: false,
            task_for_each: false,
            pumps: 0,
            partner_closed_in: 0,
            channel: None,
            _place: place,
        }
    }
}

/// The ports of a page.
#[derive(Debug, Default)]
pub(super) struct Registry {
    pub(super) entries: HashMap<u64, Entry, IdBuild>,
    /// The `BroadcastChannel`s among the entries, by key and name.
    pub(super) channels: Channels,
    next_id: u64,
    /// The ports in the records of the window messages that wait (roots of
    /// [`Registry::sweep`]).
    window_ports: HashSet<u64, IdBuild>,
    /// The ports that have neither a home nor a place in a queue (roots of
    /// [`Registry::sweep`]; module comment, "Ports in flight"). Each has an entry.
    in_flight: HashSet<u64, IdBuild>,
    /// Entries removed (closed or collected) since the last sweep.
    pub(super) churn: usize,
    /// The number of the task that started last, on whatever thread, when the lock was
    /// taken ([`PortHub::registry`]).
    task: u64,
    /// The mailboxes of the runtimes that are not on the page's thread.
    mailboxes: HashMap<RuntimeTag, PortMailbox>,
}

impl Registry {
    pub(super) fn fresh_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Removes the entry of `id` (a closed or collected port): the partner is
    /// disentangled, the waiting messages go, and the ports that travel in them are
    /// closed in turn. A worklist: chains of ports in queues can be long.
    pub(super) fn remove(&mut self, id: u64) {
        let mut work = vec![id];
        while let Some(id) = work.pop() {
            self.window_ports.remove(&id);
            self.in_flight.remove(&id);
            let Some(mut entry) = self.entries.remove(&id) else {
                continue;
            };
            if let Some(key) = &entry.channel {
                self.channels.remove(key, id);
            }
            if let Some(partner) = entry.partner.and_then(|p| self.entries.get_mut(&p))
                && partner.partner == Some(id)
            {
                partner.partner = None;
                partner.partner_closed_in = self.task;
            }
            for message in std::mem::take(&mut entry.queue) {
                work.extend(self.travelling(message.ports()));
            }
        }
    }

    /// Removes the travelling entries that nothing can deliver any more (module
    /// comment of `super`, "Lifetime"). An entry is reachable if it has a port object or a
    /// queued task, if it is in flight, or if it travels in a window message that waits or
    /// in a record in the queue of a reachable entry. One pass with a worklist.
    pub(super) fn sweep(&mut self) {
        self.churn = 0;
        let mut reached: HashSet<u64, IdBuild> = HashSet::default();
        let mut work: Vec<u64> = self
            .entries
            .iter()
            .filter(|(_, e)| e.home.is_some() || e.pumps > 0)
            .map(|(&id, _)| id)
            .chain(self.window_ports.iter().copied())
            .chain(self.in_flight.iter().copied())
            .collect();
        while let Some(id) = work.pop() {
            if !reached.insert(id) {
                continue;
            }
            let Some(entry) = self.entries.get(&id) else {
                continue;
            };
            for message in &entry.queue {
                work.extend(
                    message
                        .ports()
                        .iter()
                        .copied()
                        .filter(|port| !reached.contains(port)),
                );
            }
        }
        let lost: Vec<u64> = self
            .entries
            .keys()
            .copied()
            .filter(|id| !reached.contains(id))
            .collect();
        for id in lost {
            self.remove(id);
        }
    }

    /// [`Registry::sweep`] if enough entries went since the last one that its cost (the
    /// number of entries) is paid for (amortized constant per removal).
    pub(super) fn sweep_if_due(&mut self) {
        if self.churn > 0 && self.churn * 4 >= self.entries.len() {
            self.sweep();
        }
    }

    /// The ids among `ports` that travel (they have an entry, no home).
    fn travelling(&self, ports: &[u64]) -> Vec<u64> {
        ports
            .iter()
            .copied()
            .filter(|id| self.entries.get(id).is_some_and(|e| e.home.is_none()))
            .collect()
    }

    /// Closes those of `ports` that travel: a record that is not delivered.
    pub(super) fn close_travelling(&mut self, ports: &[u64]) {
        for id in self.travelling(ports) {
            self.remove(id);
        }
    }

    // ----- Ports in flight: each entry and exit is a part of the change it belongs to. -----

    /// The port `id` leaves its runtime (HTML "transfer steps"): it is in flight, with its
    /// queue, which is no longer enabled. A closed port stays closed.
    pub(super) fn detach(&mut self, id: u64) {
        if let Some(entry) = self.entries.get_mut(&id) {
            entry.home = None;
            entry.enabled = false;
            entry.pumps = 0;
            self.in_flight.insert(id);
        }
    }

    /// The runtime `home` adopts the port `id`; false if the port was closed on its way.
    pub(super) fn adopt(&mut self, id: u64, home: RuntimeTag) -> bool {
        self.in_flight.remove(&id);
        let Some(entry) = self.entries.get_mut(&id) else {
            return false;
        };
        entry.home = Some(home);
        true
    }

    /// The ports `ids` are in flight: their message left a queue.
    fn enter_flight(&mut self, ids: &[u64]) {
        for &id in ids {
            if self.entries.contains_key(&id) {
                self.in_flight.insert(id);
            }
        }
    }

    /// The ports `ids` are no longer in flight: their message came into a queue.
    fn leave_flight(&mut self, ids: &[u64]) {
        for id in ids {
            self.in_flight.remove(id);
        }
    }

    /// The window message that carries the ports `ids` waits in a queue.
    pub(super) fn hold_for_window(&mut self, ids: &[u64]) {
        self.leave_flight(ids);
        self.window_ports.extend(ids.iter().copied());
    }

    /// The window message that carries the ports `ids` left its queue.
    pub(super) fn unhold_for_window(&mut self, ids: &[u64]) {
        for id in ids {
            self.window_ports.remove(id);
        }
        self.enter_flight(ids);
    }

    /// The ports on their way: in flight or in a window message (tests).
    #[cfg(test)]
    pub(super) fn travellers(&self) -> impl Iterator<Item = &u64> {
        self.in_flight.iter().chain(&self.window_ports)
    }

    // ----- Messages -----

    /// The task that the port `id` wants if it has a message to deliver and no task for it: the
    /// caller queues it, which this counts. A port with a task for each message can want
    /// more than one.
    pub(super) fn want_pump(&mut self, id: u64) -> Option<Pump> {
        let entry = self.entries.get_mut(&id)?;
        let home = entry.home?;
        let most = if entry.task_for_each {
            entry.queue.len()
        } else {
            entry.queue.len().min(1)
        };
        if entry.enabled && (entry.pumps as usize) < most {
            entry.pumps += 1;
            return Some(Pump {
                id,
                home,
                mailbox: self.mailboxes.get(&home).cloned(),
            });
        }
        None
    }

    /// The end of a task of the port `id` in the runtime `home`. The listener may have sent
    /// the port away, and then the count is that of another runtime.
    pub(super) fn end_pump(&mut self, id: u64, home: RuntimeTag) {
        if let Some(entry) = self.entries.get_mut(&id)
            && entry.home == Some(home)
            && !entry.task_for_each
        {
            entry.pumps = entry.pumps.saturating_sub(1);
        }
    }

    /// True if `postMessage()` of the port `id` does nothing in the task `task` (the
    /// number of the task that the caller runs), not even the checks: the port is closed,
    /// or it has started and its partner closed before the task started (measured, cases
    /// `port-partner-closed-*`: in the same task, and for a port that has not started at
    /// any time, the call serializes and transfers).
    pub(super) fn post_does_nothing(&self, id: u64, task: u64) -> bool {
        self.entries.get(&id).is_none_or(|entry| {
            entry.enabled && entry.partner.is_none() && entry.partner_closed_in < task
        })
    }

    /// Entangles two new ports of the runtime `home`, with their places in the budget.
    pub(super) fn insert_pair(
        &mut self,
        first: u64,
        second: u64,
        home: RuntimeTag,
        places: [PortPlace; 2],
    ) {
        for ((id, partner), place) in [(first, second), (second, first)].into_iter().zip(places) {
            self.entries
                .insert(id, Entry::new(home, Some(partner), place));
        }
    }

    /// Appends the message to the queue of the entangled port of `from`; returns the id
    /// of that port. `None` if the sender has no partner: the message is dropped, its
    /// count is released and the ports in it are closed.
    pub(super) fn route(&mut self, from: u64, message: Message) -> Option<u64> {
        let target = self.entries.get(&from).and_then(|e| e.partner);
        // The partner of a port has an entry until it is closed, and then it is no
        // partner any more.
        let Some(entry) = target.and_then(|id| self.entries.get_mut(&id)) else {
            self.close_travelling(message.ports());
            return None;
        };
        for id in message.ports() {
            self.in_flight.remove(id);
        }
        entry.queue.push_back(message);
        target
    }

    /// Takes the next message of `id` if a task of the runtime `home` can deliver it. Its
    /// ports are in flight from now on.
    pub(super) fn take_message(&mut self, id: u64, home: RuntimeTag) -> Option<Message> {
        let entry = self.entries.get_mut(&id)?;
        if !entry.enabled || entry.home != Some(home) {
            return None;
        }
        let message = entry.queue.pop_front()?;
        if entry.task_for_each {
            // Its task is this one: a message that comes now gets its own at once.
            entry.pumps = entry.pumps.saturating_sub(1);
        }
        self.enter_flight(message.ports());
        Some(message)
    }
}

/// What the runtimes of a page share about messages: plain data, which holds nothing
/// that belongs to one runtime. See the module comment for the rules of the locks.
#[derive(Default)]
pub(crate) struct PortHub {
    registry: Mutex<Registry>,
    /// Ports to remove: their objects were freed, or a record that held them was
    /// dropped ([`PortHub::reap`]).
    doomed: Mutex<Vec<u64>>,
    /// True if [`PortHub::doomed`] has something: the test of each operation.
    has_doomed: AtomicBool,
    /// The port mails of other threads for runtimes of the page.
    page_mail: Mutex<Vec<PortMail>>,
    /// True if [`PortHub::page_mail`] has something: the test of each task of the page.
    has_page_mail: AtomicBool,
    /// Wakes the page's loop, from any thread.
    wake_page: OnceLock<Arc<dyn Fn() + Send + Sync>>,
    /// The pages whose `BroadcastChannel`s this page reaches.
    group: OnceLock<BroadcastGroup>,
    next_tag: AtomicU32,
    /// The tasks that the runtimes of the page have started, on all threads.
    tasks: AtomicU64,
}

impl fmt::Debug for PortHub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PortHub")
            .field("tasks", &self.tasks)
            .finish_non_exhaustive()
    }
}

impl PortHub {
    /// The registry, locked. The next call of a native, an allocation in a heap, another
    /// lock: only after the guard is gone (module comment, "Threads").
    pub(super) fn registry(&self) -> MutexGuard<'_, Registry> {
        let mut registry = self.registry.lock().unwrap_or_else(PoisonError::into_inner);
        registry.task = self.tasks.load(Ordering::Relaxed);
        registry
    }

    /// True if no lock of the hub is held now, by any thread.
    #[cfg(test)]
    pub(super) fn is_unlocked(&self) -> bool {
        self.registry.try_lock().is_ok()
            && self.doomed.try_lock().is_ok()
            && self.page_mail.try_lock().is_ok()
    }

    /// The tag of a new runtime.
    pub(super) fn new_tag(&self) -> RuntimeTag {
        self.next_tag.fetch_add(1, Ordering::Relaxed)
    }

    /// A task of a runtime starts: its number. What the last one left to remove belongs
    /// to that task. A port that closes from now on closes in no earlier task.
    #[inline]
    pub(super) fn start_task(&self) -> u64 {
        self.reap();
        self.tasks.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// The ports `ids` will be removed by the next operation of the hub. The collector
    /// calls it, and the drop of a window message, so it does not take the registry.
    pub(crate) fn doom(&self, ids: &[u64]) {
        if ids.is_empty() {
            return;
        }
        let mut doomed = self.doomed.lock().unwrap_or_else(PoisonError::into_inner);
        doomed.extend_from_slice(ids);
        self.has_doomed.store(true, Ordering::Release);
    }

    /// Removes the entries of the ports on the list. Called at the start of each
    /// operation, with no lock held.
    #[inline]
    pub(crate) fn reap(&self) {
        if self.has_doomed.load(Ordering::Acquire) {
            self.reap_doomed();
        }
    }

    #[cold]
    fn reap_doomed(&self) {
        let doomed = {
            let mut doomed = self.doomed.lock().unwrap_or_else(PoisonError::into_inner);
            self.has_doomed.store(false, Ordering::Release);
            std::mem::take(&mut *doomed)
        };
        let mut registry = self.registry();
        registry.churn += doomed.len();
        for id in doomed {
            registry.remove(id);
        }
    }

    // ----- Mails between threads -----

    /// The mails for the runtime `tag` go to `mailbox`: the runtime is not on the page's
    /// thread. Before the runtime gets a port.
    pub(super) fn register_mailbox(&self, tag: RuntimeTag, mailbox: PortMailbox) {
        self.registry().mailboxes.insert(tag, mailbox);
    }

    /// The mailbox of the runtime `tag`; `None` for a runtime of the page.
    pub(super) fn mailbox_of(&self, tag: RuntimeTag) -> Option<PortMailbox> {
        self.registry().mailboxes.get(&tag).cloned()
    }

    /// The runtime `tag` goes.
    pub(super) fn remove_mailbox(&self, tag: RuntimeTag) {
        let mailbox = self.registry().mailboxes.remove(&tag);
        // The drop of the function runs foreign code: without the lock.
        drop(mailbox);
    }

    /// The function that wakes the page's loop after a post of another thread. The first
    /// one stays.
    pub(crate) fn set_page_waker(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        if self.wake_page.set(wake).is_err() {
            log::debug!("the port hub of a page has its wake function already");
        }
    }

    /// The hub is in `group` from now on; false if it is in one already.
    pub(super) fn set_group(&self, group: &BroadcastGroup) -> bool {
        self.group.set(group.clone()).is_ok()
    }

    pub(super) fn group(&self) -> Option<&BroadcastGroup> {
        self.group.get()
    }

    /// Leaves `mail` of another thread for a runtime of the page, and wakes the page.
    pub(super) fn mail_to_page(&self, mail: PortMail) {
        {
            let mut mails = self
                .page_mail
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            mails.push(mail);
            self.has_page_mail.store(true, Ordering::Release);
        }
        if let Some(wake) = self.wake_page.get() {
            wake();
        }
    }

    /// True if another thread left a mail for the page.
    #[inline]
    pub(crate) fn has_page_mail(&self) -> bool {
        self.has_page_mail.load(Ordering::Acquire)
    }

    /// The mails of other threads for the page, in the order of their arrival.
    pub(crate) fn take_page_mail(&self) -> Vec<PortMail> {
        if !self.has_page_mail() {
            return Vec::new();
        }
        let mut mails = self
            .page_mail
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.has_page_mail.store(false, Ordering::Release);
        std::mem::take(&mut *mails)
    }

    /// The ports `ids` travel in a window message that waits (a root of the sweep) until
    /// it is delivered or dropped.
    pub(crate) fn hold_for_window(&self, ids: &[u64]) {
        if !ids.is_empty() {
            self.registry().hold_for_window(ids);
        }
    }

    /// The window message that carried the ports `ids` left its queue: they are in flight,
    /// and the caller adopts or closes them.
    pub(crate) fn unhold_for_window(&self, ids: &[u64]) {
        if !ids.is_empty() {
            self.registry().unhold_for_window(ids);
        }
    }

    /// The live ports of the page and the messages in their queues, after the removals
    /// that wait (tests and measurements).
    pub(crate) fn live(&self) -> usize {
        self.reap();
        let mut registry = self.registry();
        registry.sweep();
        registry.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A record that carries the ports `ids` and nothing else.
    fn record_with(ids: &[u64]) -> Serialized {
        Serialized::null().with_ports(ids.to_vec())
    }

    /// An entry without an object, as a port that travels.
    fn travelling_entry(partner: Option<u64>) -> Entry {
        let maker: Arc<MessageBudget> = Arc::default();
        let [place, _] = maker.admit_ports().unwrap();
        Entry {
            home: None,
            partner,
            queue: VecDeque::new(),
            enabled: false,
            task_for_each: false,
            pumps: 0,
            partner_closed_in: 0,
            channel: None,
            _place: place,
        }
    }

    /// A message of `bytes` counted in `budget`.
    fn message(budget: &Arc<MessageBudget>, ports: &[u64], bytes: usize) -> Message {
        Message::new(record_with(ports), budget.admit(bytes, "message").unwrap())
    }

    #[test]
    fn removal_disentangles_the_partner_and_frees_the_queue() {
        let mut registry = Registry::default();
        let budget: Arc<MessageBudget> = Arc::default();
        registry.entries.insert(1, travelling_entry(Some(2)));
        registry.entries.insert(2, travelling_entry(Some(1)));
        let queued = message(&budget, &[], 10);
        registry
            .entries
            .get_mut(&2)
            .unwrap()
            .queue
            .push_back(queued);
        registry.remove(2);
        assert!(!registry.entries.contains_key(&2));
        assert_eq!(registry.entries[&1].partner, None);
        assert_eq!((budget.waiting(), budget.waiting_bytes()), (0, 0));
    }

    #[test]
    fn removal_closes_the_ports_in_the_dropped_messages() {
        let mut registry = Registry::default();
        let budget: Arc<MessageBudget> = Arc::default();
        // Port 3 travels in a message that waits in the queue of 2; its
        // partner 4 is a port with an object (here: also travelling, to
        // keep the test free of the heap), and the pair 1 and 2 is closed.
        registry.entries.insert(1, travelling_entry(Some(2)));
        registry.entries.insert(2, travelling_entry(Some(1)));
        registry.entries.insert(3, travelling_entry(Some(4)));
        registry.entries.insert(4, travelling_entry(Some(3)));
        let queued = message(&budget, &[3], 5);
        registry
            .entries
            .get_mut(&2)
            .unwrap()
            .queue
            .push_back(queued);
        registry.remove(1);
        registry.remove(2);
        assert!(!registry.entries.contains_key(&3));
        assert_eq!(registry.entries[&4].partner, None);
        assert_eq!(budget.waiting(), 0);
    }

    #[test]
    fn a_message_to_a_closed_port_is_dropped_with_its_ports() {
        let mut registry = Registry::default();
        let budget: Arc<MessageBudget> = Arc::default();
        registry.entries.insert(1, travelling_entry(None));
        registry.entries.insert(3, travelling_entry(None));
        assert_eq!(registry.route(1, message(&budget, &[3], 7)), None);
        assert!(!registry.entries.contains_key(&3));
        assert_eq!(budget.waiting(), 0);
    }

    #[test]
    fn a_message_goes_to_the_queue_of_the_partner() {
        let mut registry = Registry::default();
        let budget: Arc<MessageBudget> = Arc::default();
        registry.entries.insert(1, travelling_entry(Some(2)));
        registry.entries.insert(2, travelling_entry(Some(1)));
        assert_eq!(registry.route(1, message(&budget, &[], 1)), Some(2));
        assert_eq!(registry.entries[&2].queue.len(), 1);
        assert!(registry.entries[&1].queue.is_empty());
        // No home and not enabled: no task is wanted.
        assert!(registry.want_pump(2).is_none());
    }

    /// The end of a worker has a task for each message that waits, also for one that comes
    /// while a task runs; a `MessagePort` has one.
    #[test]
    fn the_end_of_a_worker_has_a_task_for_each_message() {
        for (task_for_each, first, during) in [(true, 3, 1), (false, 1, 0)] {
            let mut registry = Registry::default();
            let budget: Arc<MessageBudget> = Arc::default();
            registry.insert_pair(1, 2, 7, budget.admit_ports().unwrap());
            for _ in 0..3 {
                registry.route(1, message(&budget, &[], 1));
            }
            let entry = registry.entries.get_mut(&2).unwrap();
            (entry.enabled, entry.task_for_each) = (true, task_for_each);
            let tasks =
                |registry: &mut Registry| std::iter::from_fn(|| registry.want_pump(2)).count();
            assert_eq!(tasks(&mut registry), first);
            assert!(registry.take_message(2, 7).is_some());
            registry.route(1, message(&budget, &[], 1));
            assert_eq!(tasks(&mut registry), during);
            registry.end_pump(2, 7);
            assert_eq!(tasks(&mut registry), 1 - during);
            assert_eq!(registry.entries[&2].pumps as usize, first);
        }
    }

    #[test]
    fn the_budget_bounds_messages_and_bytes_and_warns_once() {
        let budget: Arc<MessageBudget> = Arc::default();
        let warned = |budget: &MessageBudget| budget.warned.load(Ordering::Relaxed);
        let admit = |bytes| budget.admit(bytes, "message");
        let mut charges: Vec<Charge> = (0..MAX_WAITING).map(|_| admit(1).unwrap()).collect();
        assert!(admit(1).is_none());
        assert!(warned(&budget));
        charges.pop();
        assert!(warned(&budget), "until none waits");
        charges.push(admit(1).unwrap());
        charges.clear();
        assert!(!warned(&budget));
        let all = admit(MAX_BYTES).unwrap();
        assert!(admit(1).is_none());
        assert_eq!(budget.waiting(), 1, "a refused message does not count");
        drop(all);
        assert!(!warned(&budget));
        assert!(admit(MAX_BYTES).is_some());
        assert_eq!((budget.waiting(), budget.waiting_bytes()), (0, 0));
    }

    /// A message with `ports` in the queue of `id`, counted in the budget.
    fn queue_message(registry: &mut Registry, budget: &Arc<MessageBudget>, id: u64, ports: &[u64]) {
        let queued = message(budget, ports, 3);
        registry
            .entries
            .get_mut(&id)
            .unwrap()
            .queue
            .push_back(queued);
    }

    #[test]
    fn a_sweep_frees_a_port_that_only_its_own_queue_holds() {
        let mut registry = Registry::default();
        let budget: Arc<MessageBudget> = Arc::default();
        registry.entries.insert(1, travelling_entry(None));
        queue_message(&mut registry, &budget, 1, &[1]);
        registry.sweep();
        assert!(registry.entries.is_empty());
        assert_eq!((budget.waiting(), budget.waiting_bytes()), (0, 0));
    }

    #[test]
    fn a_sweep_frees_a_cycle_of_travelling_ports() {
        let mut registry = Registry::default();
        let budget: Arc<MessageBudget> = Arc::default();
        registry.entries.insert(1, travelling_entry(None));
        registry.entries.insert(2, travelling_entry(None));
        queue_message(&mut registry, &budget, 1, &[2]);
        queue_message(&mut registry, &budget, 2, &[1]);
        registry.sweep();
        assert!(registry.entries.is_empty());
        assert_eq!(budget.waiting(), 0);
    }

    #[test]
    fn a_sweep_keeps_what_a_root_reaches() {
        let mut registry = Registry::default();
        let budget: Arc<MessageBudget> = Arc::default();
        // 1 has a task (root); its queue carries 2, whose queue carries 3.
        // 4 travels in a window message. 5 is garbage.
        for id in 1..=5 {
            registry.entries.insert(id, travelling_entry(None));
        }
        registry.entries.get_mut(&1).unwrap().pumps = 1;
        queue_message(&mut registry, &budget, 1, &[2]);
        queue_message(&mut registry, &budget, 2, &[3]);
        registry.window_ports.insert(4);
        registry.sweep();
        let mut kept: Vec<u64> = registry.entries.keys().copied().collect();
        kept.sort_unstable();
        assert_eq!(kept, [1, 2, 3, 4]);
        assert_eq!(budget.waiting(), 2);
    }

    #[test]
    fn a_sweep_is_due_when_the_churn_pays_for_it() {
        let mut registry = Registry::default();
        for id in 1..=40 {
            registry.entries.insert(id, travelling_entry(None));
        }
        registry.churn = 5;
        registry.sweep_if_due();
        assert_eq!(registry.entries.len(), 40, "5 * 4 < 40: not due");
        registry.churn = 10;
        registry.sweep_if_due();
        assert!(registry.entries.is_empty());
        assert_eq!(registry.churn, 0);
    }

    #[test]
    fn ids_are_never_reused() {
        let mut registry = Registry::default();
        let first = registry.fresh_id();
        registry.entries.insert(first, travelling_entry(None));
        registry.remove(first);
        assert_ne!(registry.fresh_id(), first);
    }

    #[test]
    fn a_long_chain_of_ports_in_queues_goes_without_recursion() {
        let mut registry = Registry::default();
        let budget: Arc<MessageBudget> = Arc::default();
        let last = 1_000_000;
        for id in 1..=last {
            registry.entries.insert(id, travelling_entry(None));
            if id > 1 {
                let queued = message_unbounded(&budget, id);
                registry
                    .entries
                    .get_mut(&(id - 1))
                    .unwrap()
                    .queue
                    .push_back(queued);
            }
        }
        registry.remove(1);
        assert!(registry.entries.is_empty());
    }

    /// A message that carries the port `id`, outside the bound of the budget.
    fn message_unbounded(budget: &Arc<MessageBudget>, id: u64) -> Message {
        budget.waiting.fetch_add(ONE_MESSAGE, Ordering::Relaxed);
        Message::new(
            record_with(&[id]),
            Charge {
                budget: Arc::clone(budget),
                bytes: 0,
                settled: false,
            },
        )
    }

    #[test]
    fn a_message_that_counts_for_its_sender_goes_back_with_its_drop() {
        let sender: Arc<MessageBudget> = Arc::default();
        let other: Arc<MessageBudget> = Arc::default();
        let mut registry = Registry::default();
        registry.entries.insert(1, travelling_entry(Some(2)));
        registry.entries.insert(2, travelling_entry(Some(1)));
        registry.route(1, message(&sender, &[], 100));
        assert_eq!(sender.waiting_bytes(), 100);
        assert_eq!(other.waiting_bytes(), 0);
        registry.remove(2);
        assert_eq!(sender.waiting_bytes(), 0);
    }

    #[test]
    fn a_port_counts_for_the_runtime_that_made_it() {
        let maker: Arc<MessageBudget> = Arc::default();
        let mut registry = Registry::default();
        registry.insert_pair(1, 2, 7, maker.admit_ports().unwrap());
        assert_eq!(maker.ports(), 2);
        registry.entries.get_mut(&1).unwrap().home = Some(8);
        registry.remove(1);
        assert_eq!(maker.ports(), 1);
        registry.remove(2);
        assert_eq!(maker.ports(), 0);
    }
}
