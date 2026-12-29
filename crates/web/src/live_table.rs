//! The objects of a runtime that hold a connection: `WebSocket` (`web_socket.rs`) and
//! `EventSource` (`event_source.rs`); ADR 0072 section 4.
//!
//! A task and the network know such an object by an id, and the table is the only way
//! from the id to the object. It does not hold the object: the collector keeps the object
//! while a script can reach it, while it has a task, and while the rule of its interface
//! says so (the "garbage collection" section of the standard,
//! <https://websockets.spec.whatwg.org/#garbage-collection>).
//! An object that the collector frees takes its entry along ([`Place`]).

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use swb_js::{Gc, Generic, HostData, Object, Runtime, Tracer, VmError, VmResult};

use crate::event_loop::{Task, page_now};
use crate::events::{Extra, TargetData, fire_at_object};
use crate::generated as g;
use crate::state::{DocKey, state, state_mut};

/// An object of the table.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Live {
    pub(crate) object: Gc<Object>,
    data: Gc<Generic>,
    /// The document whose tasks the object gets.
    pub(crate) doc: DocKey,
    /// The realm of the object: the object ends with its window.
    realm: u32,
    /// A task of the object is queued.
    queued: bool,
    /// The object waits for an answer that the loops of the page wait for too.
    pub(crate) busy: bool,
}

/// The objects of one interface, in the order of their creation.
#[derive(Debug, Default)]
pub(crate) struct LiveTable {
    next: Cell<u64>,
    entries: RefCell<BTreeMap<u64, Live>>,
}

/// The place of an object in its table, in the state of the object: its drop removes the
/// entry.
#[derive(Debug)]
pub(crate) struct Place {
    pub(crate) id: u64,
    table: Rc<LiveTable>,
}

impl Drop for Place {
    fn drop(&mut self) {
        self.table.remove(self.id);
    }
}

impl LiveTable {
    /// Adds `object` of the current document and the realm `realm`. The caller puts the place
    /// into the state of the object. The object of a document that has gone gets a place
    /// without an entry: nothing wakes it, and nothing keeps it.
    pub(crate) fn add(
        self: &Rc<LiveTable>,
        rt: &Runtime,
        object: Gc<Object>,
        realm: u32,
    ) -> VmResult<Place> {
        let Some((_, HostData::Generic(data))) = rt.host_object(object.into()) else {
            return Err(VmError::type_error("Illegal invocation"));
        };
        let id = self.next.get() + 1;
        self.next.set(id);
        let doc = &state(rt)?.doc;
        if !doc.retired {
            self.entries.borrow_mut().insert(
                id,
                Live {
                    object,
                    data,
                    doc: doc.key,
                    realm,
                    queued: false,
                    busy: false,
                },
            );
        }
        Ok(Place {
            id,
            table: Rc::clone(self),
        })
    }

    pub(crate) fn get(&self, id: u64) -> Option<Live> {
        self.entries.borrow().get(&id).copied()
    }

    /// Removes the entry `id`: nothing wakes the object any more.
    pub(crate) fn remove(&self, id: u64) {
        // The table is not borrowed while the collector runs.
        if let Ok(mut entries) = self.entries.try_borrow_mut() {
            entries.remove(&id);
        }
    }

    pub(crate) fn set_busy(&self, id: u64, busy: bool) {
        if let Some(live) = self.entries.borrow_mut().get_mut(&id) {
            live.busy = busy;
        }
    }

    /// Marks a task of the object `id` as queued; false if one is queued already, or the
    /// object has gone.
    pub(crate) fn mark_queued(&self, id: u64) -> bool {
        self.entries
            .borrow_mut()
            .get_mut(&id)
            .is_some_and(|live| !std::mem::replace(&mut live.queued, true))
    }

    /// The task of the object `id` runs: the object, if it is still there.
    pub(crate) fn start_task(&self, id: u64) -> Option<Live> {
        let mut entries = self.entries.borrow_mut();
        let live = entries.get_mut(&id)?;
        live.queued = false;
        Some(*live)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.borrow().is_empty()
    }

    /// The number of objects in the table.
    pub(crate) fn len(&self) -> usize {
        self.entries.borrow().len()
    }

    /// True if an object waits for an answer ([`Live::busy`]).
    pub(crate) fn any_busy(&self) -> bool {
        self.entries.borrow().values().any(|live| live.busy)
    }

    /// The objects with their ids.
    pub(crate) fn all(&self) -> Vec<(u64, Gc<Object>)> {
        self.entries
            .borrow()
            .iter()
            .map(|(&id, live)| (id, live.object))
            .collect()
    }

    /// Takes the objects of the realm `realm` out of the table.
    pub(crate) fn take_realm(&self, realm: u32) -> Vec<Gc<Object>> {
        let mut gone = Vec::new();
        self.entries.borrow_mut().retain(|_, live| {
            let stays = live.realm != realm;
            if !stays {
                gone.push(live.object);
            }
            stays
        });
        gone
    }

    /// Takes the objects of the realm `realm`, or all of them, out of the table.
    pub(crate) fn take(&self, realm: Option<u32>) -> Vec<Gc<Object>> {
        match realm {
            Some(realm) => self.take_realm(realm),
            None => self.take_all(),
        }
    }

    /// Takes all objects out of the table.
    pub(crate) fn take_all(&self) -> Vec<Gc<Object>> {
        let entries = std::mem::take(&mut *self.entries.borrow_mut());
        entries.values().map(|live| live.object).collect()
    }

    /// Reports the objects that the collector must keep: those with a task, and those that
    /// `keep` names.
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>, keep: impl Fn(&Live, &TargetData) -> bool) {
        // Nothing is borrowed while the heap allocates.
        let Ok(entries) = self.entries.try_borrow() else {
            return;
        };
        for live in entries.values() {
            let kept = live.queued
                || tracer
                    .peek::<TargetData>(live.data)
                    .is_some_and(|data| keep(live, data));
            if kept {
                tracer.object(live.object);
            }
        }
    }
}

/// Queues the task of the object `id` (`task` makes it), unless one is queued.
pub(crate) fn queue(
    rt: &mut Runtime,
    table: &LiveTable,
    id: u64,
    task: impl FnOnce(u64) -> Task,
) -> VmResult<()> {
    let Some(live) = table.get(id) else {
        return Ok(());
    };
    if !table.mark_queued(id) {
        return Ok(());
    }
    let now = page_now(rt);
    let tasks = &mut state_mut(rt)?.event_loop.tasks;
    let seq = tasks.take_seq();
    tasks.push_for(live.doc, now, seq, task(id));
    Ok(())
}

/// Fires the plain event `kind` (no data, no bubbling) at `object`.
pub(crate) fn fire_plain(rt: &mut Runtime, object: Gc<Object>, kind: &str) -> VmResult<()> {
    fire_at_object(rt, object, g::EVENT, kind, false, Extra::None).map(drop)
}

/// The state of the object `object`, which `part` finds in the data of its event target.
pub(crate) fn state_of<T>(
    rt: &mut Runtime,
    object: Gc<Object>,
    part: impl FnOnce(&mut TargetData) -> Option<&mut T>,
) -> VmResult<&mut T> {
    let illegal = || VmError::type_error("Illegal invocation");
    let Some((_, HostData::Generic(handle))) = rt.host_object(object.into()) else {
        return Err(illegal());
    };
    let data = rt
        .heap_mut()
        .generic_mut::<TargetData>(handle)
        .map_err(|_| illegal())?;
    part(data).ok_or_else(illegal)
}
