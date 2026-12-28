//! The pair of ports between a worker and its owner (HTML "outside port" and "inside
//! port", <https://html.spec.whatwg.org/multipage/workers.html#run-a-worker>; ADR 0057
//! section 6).
//!
//! The two ends are ports of the hub like any other, so they have its queues, its order,
//! its budget and its transfer. No `MessagePort` object stands for them: the object of the
//! owner's end is the `Worker`, that of the worker's end is the global object, and the
//! `message` events fire there. The owner's end delivers from the start. The worker's end
//! travels to the thread of the worker as a [`WorkerPort`] and delivers after the script
//! ran.
//!
//! What a worker tells its owner besides messages, a [`WorkerReport`], is an entry of the
//! same queue: an uncaught exception keeps its place among the messages (measured, case
//! `errors-and-messages-in-order` of `tools/probes/workers-thread.json`), counts in the
//! same budget, and goes with the port at `terminate()`.

use std::rc::Rc;
use std::sync::Arc;

use swb_js::{Gc, Generic, Object, Runtime, Tracer, VmResult};

use super::hub::{Content, Entry, Message, MessageBudget, PortHub, WorkerReport};
use super::{PortMail, PortObject, Ports, enable_id, make_room, ports_of, queue_pump};
use crate::bindings::{self as b, Cx};
use crate::events::TargetData;
use crate::state::state_mut;
use crate::workers::WorkerHandle;

/// What the object of a port is.
#[derive(Debug)]
pub(super) enum Role {
    /// A `MessagePort`.
    Port,
    /// A `Worker`, with its data and its worker.
    Outside {
        data: Gc<Generic>,
        handle: Arc<dyn WorkerHandle>,
    },
    /// The global object of the worker.
    Inside,
    /// A `BroadcastChannel`, with its data. It has no partner (`channels.rs`).
    Broadcast { data: Gc<Generic> },
}

impl Role {
    /// True if an object of this role, whose partner is not in this heap, is a root of the
    /// collector. A `MessagePort` is one while it is enabled. A `Worker` is one while its
    /// worker runs and a listener can hear it (ADR 0057 section 8): the rule of the ports
    /// would keep each `Worker` for ever, because its end is enabled from the start.
    pub(super) fn is_root(&self, entry: &Entry, tracer: &Tracer<'_>) -> bool {
        match self {
            Role::Port => entry.enabled,
            Role::Outside { data, handle } => {
                !handle.ended()
                    && tracer
                        .peek::<TargetData>(*data)
                        .is_some_and(|data| data.hears(&["message", "messageerror", "error"]))
            }
            Role::Broadcast { data } => tracer
                .peek::<TargetData>(*data)
                .is_some_and(|data| data.hears(&["message", "messageerror"])),
            // The global object is a root of its realm.
            Role::Inside => false,
        }
    }
}

/// The worker's end of the pair on its way to the thread of the worker. Its drop closes
/// it, so a worker that never starts leaves nothing behind.
#[derive(Debug)]
pub struct WorkerPort {
    hub: Arc<PortHub>,
    id: u64,
    /// For a report before the worker has a runtime.
    budget: Arc<MessageBudget>,
    /// True once a runtime has it.
    adopted: bool,
}

impl WorkerPort {
    /// The worker cannot run: an `error` event without details at the `Worker`, at the page
    /// time `now` or later. Any thread.
    pub fn fail(self, now: f64) {
        let report = WorkerReport::Failed;
        let Some(charge) = self.budget.admit(super::hub::WAITING_OVERHEAD, "report") else {
            return;
        };
        let pump = {
            let mut registry = self.hub.registry();
            let message = Message {
                content: Content::Report(report),
                charge,
            };
            let target = registry.route(self.id, message);
            target.and_then(|id| registry.want_pump(id))
        };
        if let Some(pump) = pump {
            let mail = PortMail {
                home: pump.home,
                id: pump.id,
                due: now,
            };
            match pump.mailbox {
                Some(mailbox) => mailbox.deliver(mail),
                None => self.hub.mail_to_page(mail),
            }
        }
    }
}

impl Drop for WorkerPort {
    fn drop(&mut self) {
        if !self.adopted {
            self.hub.doom(&[self.id]);
        }
    }
}

/// Makes the pair of a new worker: the id of the owner's end, whose home is this runtime
/// and which is enabled, and the worker's end, which is in flight. They count as the ports
/// of a `MessageChannel`. `reports` is the budget of a report before the worker runs.
pub(crate) fn new_pair(
    cx: &mut Cx<'_>,
    ports: &Rc<Ports>,
    reports: MessageBudget,
) -> b::Result<(u64, WorkerPort)> {
    let places = make_room(cx, ports, "Worker")?;
    let mut registry = ports.hub.registry();
    let (outside, inside) = (registry.fresh_id(), registry.fresh_id());
    registry.insert_pair(outside, inside, ports.tag, places);
    for id in [outside, inside] {
        if let Some(entry) = registry.entries.get_mut(&id) {
            entry.enabled = id == outside;
            entry.task_for_each = true;
        }
    }
    registry.detach(inside);
    drop(registry);
    let port = WorkerPort {
        hub: Arc::clone(&ports.hub),
        id: inside,
        budget: Arc::new(reports),
        adopted: false,
    };
    Ok((outside, port))
}

/// The `Worker` object `object` of `realm` with the data `data` is the object of the end
/// `id`.
pub(crate) fn bind_outside(
    ports: &Ports,
    id: u64,
    (object, realm): (Gc<Object>, u32),
    data: Gc<Generic>,
    handle: Arc<dyn WorkerHandle>,
) {
    let role = Role::Outside { data, handle };
    ports.objects.borrow_mut().insert(
        id,
        PortObject {
            object,
            realm,
            role,
        },
    );
}

/// `terminate()`: the owner's end closes, with the messages that wait in it (measured,
/// case `terminate-drops-what-waits`).
pub(crate) fn close_outside(ports: &Ports, id: u64) {
    ports.objects.borrow_mut().remove(&id);
    ports.hub.reap();
    ports.hub.registry().remove(id);
}

/// The runtime of the worker gets its end. It does not deliver yet ([`start_inside`]).
pub(crate) fn adopt_inside(rt: &mut Runtime, mut port: WorkerPort) -> VmResult<()> {
    let ports = ports_of(rt)?;
    let object = rt.global(0)?;
    let state = state_mut(rt)?;
    let Some(worker) = &mut state.worker else {
        return Ok(());
    };
    worker.port = Some(port.id);
    port.adopted = true;
    ports.hub.registry().adopt(port.id, ports.tag);
    ports.objects.borrow_mut().insert(
        port.id,
        PortObject {
            object,
            realm: 0,
            role: Role::Inside,
        },
    );
    Ok(())
}

/// The worker's end starts to deliver what waits in it.
pub(crate) fn start_inside(rt: &mut Runtime) -> VmResult<()> {
    let port = state_mut(rt)?.worker.as_ref().and_then(|w| w.port);
    port.map_or(Ok(()), |id| enable_id(rt, id))
}

/// Sends `report` to the owner of the worker. False if nobody can get it: the owner or its
/// `Worker` is gone.
pub(crate) fn report(rt: &mut Runtime, report: WorkerReport) -> VmResult<bool> {
    let ports = ports_of(rt)?;
    let port = state_mut(rt)?.worker.as_ref().and_then(|w| w.port);
    let Some(id) = port else {
        return Ok(false);
    };
    ports.hub.reap();
    let Some(charge) = ports.admit_as(report.bytes(), "report") else {
        // The warning about the full queue said it.
        return Ok(true);
    };
    let (target, pump) = {
        let mut registry = ports.hub.registry();
        let message = Message {
            content: Content::Report(report),
            charge,
        };
        let target = registry.route(id, message);
        (target, target.and_then(|id| registry.want_pump(id)))
    };
    queue_pump(rt, &ports, pump)?;
    Ok(target.is_some())
}
