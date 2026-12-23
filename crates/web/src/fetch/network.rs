//! The bodies of `fetch()` responses that arrive in parts (M22 step 6, ADR
//! 0058 section 5): the runtime's side of a [`swb_net::Incoming`]. Fetch
//! Standard: the body of a response is a stream that the network fills as
//! the bytes come ("HTTP-network fetch", the steps after the response's
//! head, <https://fetch.spec.whatwg.org/#http-network-fetch>), queued on the
//! networking task source; "abort fetch" errors it
//! (<https://fetch.spec.whatwg.org/#abort-fetch>, `fetch/mod.rs`).
//!
//! - [`NetBody`] is one reader of a body: a cursor of the `Incoming`. The
//!   `Response` holds one (`Content::Network`); `clone()` makes a second at
//!   the same position; the first read of `body` moves it into the stream's
//!   source (`Source::Network`), `text()` and the others into the read
//!   (`consume.rs`). Its drop closes the cursor: when the last reader goes,
//!   the body is cancelled and the download stops.
//! - [`Bodies`] is the table of the runtime's open bodies: the `Incoming`
//!   (no reader), the document, and what waits for the next part (a stream
//!   whose pull found no bytes, a read that waits for the end). Only what
//!   waits is held there: a body that nobody reads can be collected.
//! - **Real time.** The thread of the loader writes the parts and signals
//!   the [`swb_net::BodyWake`] of the runtime's loop; the engine then calls
//!   [`poll`] (`ScriptRuntime::poll_bodies`), which queues one task
//!   ([`Task::BodyPart`], the networking task source) for each body with
//!   news and something that waits. The task gives the waiting readers what
//!   arrived. A pull that finds bytes takes them at once, without a task.
//! - **Virtual time** (and a host without a wake-up): the response arrives
//!   when its body has ended; the body is staged in its `Incoming` and shown
//!   64 KiB at a time ([`open_staged`]): the first part with the head, each
//!   later one in a task of its own, so that two runs give the same order of
//!   tasks.

use std::collections::HashMap;
use std::sync::Arc;

use swb_js::{Gc, Object, Runtime, Tracer, VmResult};
use swb_net::{BodyEnd, BodyOutcome, Incoming, Reservation, Taken};

use crate::event_loop::Task;
use crate::performance::resource::ResourceLoad;
use crate::state::{DocKey, engine_mut, state, state_mut};

/// The part of a staged body that one task shows (virtual time).
const STAGED_PART: usize = 64 << 10;

/// The most bytes that one pull of a body's stream gives (ADR 0058
/// section 5).
pub(crate) const MAX_CHUNK: usize = 2 << 20;

/// The heap cost of one network body besides its bytes (the `Incoming` and
/// the entry of the table), charged to its `Response`.
pub(crate) const BODY_COST: usize = 256;

/// One reader of a body that arrives in parts.
#[derive(Debug)]
pub(crate) struct NetBody {
    incoming: Arc<Incoming>,
    cursor: usize,
    /// The key of the body in [`Bodies`].
    tag: u64,
}

impl NetBody {
    /// Another reader at the same position (`clone()`).
    pub(crate) fn fork(&self) -> NetBody {
        NetBody {
            incoming: Arc::clone(&self.incoming),
            cursor: self.incoming.fork_cursor(self.cursor),
            tag: self.tag,
        }
    }

    /// Up to `max` bytes, and the end if this reader is there.
    pub(crate) fn take(&self, max: usize) -> Taken {
        self.incoming.take(self.cursor, max)
    }

    /// The bytes that this reader can take now.
    pub(crate) fn available(&self) -> u64 {
        self.incoming.available(self.cursor)
    }

    pub(crate) fn tag(&self) -> u64 {
        self.tag
    }

    pub(crate) fn incoming(&self) -> &Arc<Incoming> {
        &self.incoming
    }
}

impl Drop for NetBody {
    fn drop(&mut self) {
        self.incoming.close_cursor(self.cursor);
    }
}

/// What waits for the next part of a body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Waiter {
    /// The controller of a body's stream whose pull found no bytes.
    Pull(Gc<Object>),
    /// A read of the whole body (`consume.rs`).
    Read(Gc<Object>),
}

impl Waiter {
    fn object(self) -> Gc<Object> {
        match self {
            Waiter::Pull(object) | Waiter::Read(object) => object,
        }
    }
}

#[derive(Debug)]
struct Entry {
    incoming: Arc<Incoming>,
    doc: DocKey,
    waiters: Vec<Waiter>,
    /// A task of the body is queued.
    queued: bool,
    /// The body is staged (virtual time): each task shows one part.
    staged: bool,
    /// The resource entry that the end of the body makes.
    load: Option<ResourceLoad>,
}

/// The open bodies of a runtime: see the module comment.
#[derive(Debug, Default)]
pub(crate) struct Bodies {
    next: u64,
    open: HashMap<u64, Entry>,
    /// The page time of the last collection for a request that did not fit.
    last_collection: Option<f64>,
}

impl Bodies {
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        for entry in self.open.values() {
            for waiter in &entry.waiters {
                tracer.object(waiter.object());
            }
        }
    }

    /// True while a body arrives and its thread does not wait for the page,
    /// or a staged body has parts to show: work that the page's loops wait
    /// for.
    pub(crate) fn has_arriving(&self) -> bool {
        self.open.values().any(|entry| {
            if entry.staged {
                entry.queued
            } else {
                entry.incoming.is_arriving()
            }
        })
    }
}

/// A new body for a `fetch()` that the network delivers at its head, if the
/// host's loop can be woken for its parts (real time).
pub(crate) fn new_incoming(rt: &mut Runtime) -> VmResult<Option<Arc<Incoming>>> {
    if state(rt)?.doc.clock.page.is_virtual() {
        return Ok(None);
    }
    let Ok(host) = engine_mut(rt) else {
        return Ok(None);
    };
    Ok(host.body_wake().map(|wake| Incoming::new(Some(wake))))
}

/// The first reader of `incoming`, a body whose thread writes it; the body
/// joins the table.
pub(crate) fn open(
    rt: &mut Runtime,
    incoming: Arc<Incoming>,
    load: Option<ResourceLoad>,
) -> VmResult<NetBody> {
    let tag = insert(rt, &incoming, false)?;
    if let Some(entry) = state_mut(rt)?.bodies.open.get_mut(&tag) {
        entry.load = load;
    }
    // What came before the body joined the table set the news without a
    // look that could clear it: clear it now, so that the next part signals
    // again (its readers look at the body directly first).
    incoming.take_news();
    let cursor = incoming.open_cursor();
    // A short body may be there already, with no wake-up to come.
    record_ended(rt)?;
    Ok(NetBody {
        incoming,
        cursor,
        tag,
    })
}

/// Makes the resource entries of the bodies that ended.
fn record_ended(rt: &mut Runtime) -> VmResult<()> {
    let app = state_mut(rt)?;
    let ended: Vec<(DocKey, ResourceLoad, Option<BodyOutcome>)> = app
        .bodies
        .open
        .values_mut()
        .filter(|entry| entry.load.is_some() && entry.incoming.is_done())
        .filter_map(|entry| {
            let load = entry.load.take()?;
            Some((entry.doc, load, entry.incoming.outcome()))
        })
        .collect();
    for (doc, mut load, outcome) in ended {
        if let (Some(outcome), Some(timing)) = (outcome, load.timing.as_mut()) {
            timing.response_end = outcome.end;
            if let (Some(details), Some((coded, decoded))) =
                (timing.details.as_mut(), outcome.sizes)
            {
                details.encoded_size = coded;
                details.decoded_size = decoded;
            }
        }
        // The entry belongs to the document that made the request.
        let entered = crate::state::switch_if_other(rt, doc)?;
        let recorded = crate::performance::resource::record(rt, load);
        crate::state::leave(rt, entered);
        recorded?;
    }
    Ok(())
}

/// The reader of `incoming` for an owner that looks at the body itself, outside
/// the table (`event_source.rs`): the body is no work that the page's loops
/// wait for.
pub(crate) fn open_alone(incoming: Arc<Incoming>) -> NetBody {
    let cursor = incoming.open_cursor();
    NetBody {
        incoming,
        cursor,
        tag: 0,
    }
}

/// A body that arrived whole (virtual time, a local request, a worker's
/// answer): it is shown 64 KiB at a time, one task each, as if it came in
/// parts. `reservation` holds its bytes in the document's budget until they
/// are read.
pub(crate) fn open_staged(
    rt: &mut Runtime,
    bytes: Vec<u8>,
    reservation: Option<Arc<Reservation>>,
) -> VmResult<NetBody> {
    let incoming = Incoming::new(None);
    let cursor = incoming.open_cursor();
    incoming.stage(bytes, reservation);
    // The first part comes with the head, so a small body costs no task
    // more than a whole one did before (M22 step 6).
    let tag = if incoming.reveal(STAGED_PART) {
        let bodies = &mut state_mut(rt)?.bodies;
        bodies.next += 1;
        bodies.next
    } else {
        let tag = insert(rt, &incoming, true)?;
        queue_task(rt, tag)?;
        tag
    };
    Ok(NetBody {
        incoming,
        cursor,
        tag,
    })
}

fn insert(rt: &mut Runtime, incoming: &Arc<Incoming>, staged: bool) -> VmResult<u64> {
    let app = state_mut(rt)?;
    let doc = app.doc.key;
    let bodies = &mut app.bodies;
    bodies.next += 1;
    let tag = bodies.next;
    bodies.open.insert(
        tag,
        Entry {
            incoming: Arc::clone(incoming),
            doc,
            waiters: Vec::new(),
            queued: false,
            staged,
            load: None,
        },
    );
    Ok(tag)
}

/// Queues the task of the body `tag` in its document, unless one is queued.
fn queue_task(rt: &mut Runtime, tag: u64) -> VmResult<()> {
    let app = state_mut(rt)?;
    let Some(entry) = app.bodies.open.get_mut(&tag) else {
        return Ok(());
    };
    if std::mem::replace(&mut entry.queued, true) {
        return Ok(());
    }
    let doc = entry.doc;
    let due = app.doc.clock.page_now();
    let seq = app.event_loop.tasks.take_seq();
    app.event_loop
        .tasks
        .push_for(doc, due, seq, Task::BodyPart(tag));
    Ok(())
}

/// `waiter` waits for the next part of the body `tag`. False if the body is
/// not in the table (it ended: the caller reads the end).
pub(crate) fn wait(rt: &mut Runtime, tag: u64, waiter: Waiter) -> VmResult<bool> {
    let app = state_mut(rt)?;
    let Some(entry) = app.bodies.open.get_mut(&tag) else {
        return Ok(false);
    };
    // At most one pull or read per reader of the body: bounded by the
    // readers, which the heap counts. A part that came after the reader
    // looked set the news, and the poll that follows sees this waiter.
    if !entry.waiters.contains(&waiter) {
        entry.waiters.push(waiter);
    }
    Ok(true)
}

/// The wake-up of the runtime's loop came: a task for each body that has
/// news and a waiting reader. Bodies that are done and that nobody waits
/// for leave the table.
pub(crate) fn poll(rt: &mut Runtime) -> VmResult<()> {
    record_ended(rt)?;
    let mut due = Vec::new();
    {
        let bodies = &mut state_mut(rt)?.bodies;
        bodies.open.retain(|&tag, entry| {
            if entry.staged {
                return true;
            }
            let news = entry.incoming.take_news();
            if news && !entry.waiters.is_empty() {
                due.push(tag);
            }
            !(entry.waiters.is_empty() && !entry.queued && entry.incoming.is_done())
        });
    }
    for tag in due {
        queue_task(rt, tag)?;
    }
    Ok(())
}

/// The task of the body `tag`: a staged body shows its next part; the
/// waiting readers get what is there.
pub(crate) fn run_task(rt: &mut Runtime, tag: u64) -> VmResult<()> {
    // Before the waiting readers: a `text()` that resolves sees the entry.
    record_ended(rt)?;
    let (waiters, staged, incoming) = {
        let app = state_mut(rt)?;
        let Some(entry) = app.bodies.open.get_mut(&tag) else {
            return Ok(());
        };
        entry.queued = false;
        (
            std::mem::take(&mut entry.waiters),
            entry.staged,
            Arc::clone(&entry.incoming),
        )
    };
    // Out of the table, the waiters live as long as this task's scope.
    for waiter in &waiters {
        rt.heap_mut().record(waiter.object());
    }
    let mut shown_all = true;
    if staged {
        shown_all = incoming.is_cancelled() || incoming.reveal(STAGED_PART);
        if !shown_all {
            queue_task(rt, tag)?;
        }
    }
    for waiter in waiters {
        match waiter {
            Waiter::Pull(controller) => crate::streams::body_source::network_ready(rt, controller)?,
            Waiter::Read(read) => super::consume::drain(rt, read)?,
        }
    }
    let app = state_mut(rt)?;
    if let Some(entry) = app.bodies.open.get(&tag)
        && entry.waiters.is_empty()
        && !entry.queued
        && shown_all
        && entry.incoming.is_done()
    {
        app.bodies.open.remove(&tag);
    }
    Ok(())
}

/// The task of the body `tag` was dropped (its document left its frame):
/// the body leaves the table, with what waits for it.
pub(crate) fn forget(rt: &mut Runtime, tag: u64) {
    if let Ok(app) = state_mut(rt) {
        app.bodies.open.remove(&tag);
    }
}

/// True at most once per second of page time: a request that the budget
/// refused may collect garbage and try again.
pub(crate) fn collection_due(rt: &mut Runtime) -> VmResult<bool> {
    let app = state_mut(rt)?;
    let now = app.doc.clock.page_now();
    let bodies = &mut app.bodies;
    if bodies.last_collection.is_some_and(|at| now - at < 1000.0) {
        return Ok(false);
    }
    bodies.last_collection = Some(now);
    Ok(true)
}

/// The readers that wait for the body `tag` (an abort fails them at once).
pub(crate) fn take_waiters(rt: &mut Runtime, tag: u64) -> VmResult<Vec<Waiter>> {
    let app = state_mut(rt)?;
    Ok(app
        .bodies
        .open
        .get_mut(&tag)
        .map(|entry| std::mem::take(&mut entry.waiters))
        .unwrap_or_default())
}

/// The message of a body that failed: what Chromium's stream errors with
/// (measured: `TypeError: network error`).
pub(crate) const NETWORK_ERROR: &str = "network error";

/// Logs the failure of a body.
pub(crate) fn log_end(end: &BodyEnd) {
    if let BodyEnd::Failed(reason) = end {
        log::debug!("a fetch() body failed: {reason}");
    }
}
