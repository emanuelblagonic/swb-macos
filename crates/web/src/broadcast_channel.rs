//! `BroadcastChannel` (HTML §9.5 "Broadcasting to other browsing contexts",
//! <https://html.spec.whatwg.org/multipage/web-messaging.html#broadcasting-to-other-browsing-contexts>;
//! ADR 0072 section 9, ADR 0165 section 6).
//!
//! A channel is an entry of the port hub without a partner (`message_port/channels.rs`): it
//! has the queue, the tasks, the budget and the mails between threads that a `MessagePort`
//! has. The hub knows the channels of the page by the storage key of their document and
//! their name. The hubs of the pages of one process can form a [`BroadcastGroup`]: a message
//! then goes to the channels of all of them.
//!
//! Measured in Chromium 148: the receivers are those that are open at the call, in the order
//! of their creation; the sender gets nothing; `event.origin` is the origin of the sender;
//! a closed channel throws before the message is serialized. A document with an opaque
//! origin reaches only itself and its workers.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use swb_js::{Gc, HostData, Object, Runtime, Value, VmError, VmResult};

use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::events::TargetData;
use crate::generated as g;
use crate::live_table::state_of;
use crate::message_port::{self, Ports, channels};
use crate::state::{WebState, engine, state_mut};

pub use crate::message_port::channels::BroadcastGroup;

/// The state of a `BroadcastChannel`, in the `TargetData` of the object. Its drop closes the
/// channel.
pub(crate) struct ChannelState {
    /// The entry of the hub.
    id: u64,
    name: String,
    closed: bool,
    ports: Rc<Ports>,
}

impl fmt::Debug for ChannelState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChannelState")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("closed", &self.closed)
            .finish_non_exhaustive()
    }
}

impl ChannelState {
    pub(crate) fn heap_size(&self) -> usize {
        self.name.capacity()
    }
}

impl Drop for ChannelState {
    fn drop(&mut self) {
        channels::collected(&self.ports, self.id);
    }
}

/// The storage key of the current document or worker, as text: channels with equal keys and
/// names reach each other. An opaque origin gets a key that no other document has.
pub(crate) fn key_of(rt: &mut Runtime) -> VmResult<Arc<str>> {
    let doc = &mut state_mut(rt)?.doc;
    if let Some(key) = &doc.broadcast_key {
        return Ok(Arc::clone(key));
    }
    doc.note_storage_key();
    let key = match &doc.storage_key {
        Some(Ok(key)) => Arc::from(key.text()),
        _ => own_key(),
    };
    doc.broadcast_key = Some(Arc::clone(&key));
    Ok(key)
}

/// A key that nothing else in the process has.
pub(crate) fn own_key() -> Arc<str> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    // No origin starts with NUL.
    Arc::from(format!("\0{}", NEXT.fetch_add(1, Ordering::Relaxed)))
}

fn channel_mut(rt: &mut Runtime, object: Gc<Object>) -> VmResult<&mut ChannelState> {
    state_of(rt, object, |data| data.channel.as_deref_mut())
}

impl g::broadcast_channel::BroadcastChannelImpl for WebState {
    fn constructor(cx: &mut Cx<'_>, name: String) -> b::Result<Gc<Object>> {
        let ports = message_port::ports_of(cx.rt)?;
        let key = key_of(cx.rt)?;
        let place = channels::make_place(cx, &ports)?;
        let id = channels::fresh_id(&ports);
        // The entry comes last, with no allocation after it.
        let mut data = TargetData::default();
        data.channel = Some(Box::new(ChannelState {
            id,
            name: name.clone(),
            closed: false,
            ports: Rc::clone(&ports),
        }));
        let data = cx.rt.alloc_host_data(data)?;
        let object = cx.new_instance::<WebState>(data)?;
        let Some((_, HostData::Generic(data))) = cx.rt.host_object(object.into()) else {
            return Err(VmError::type_error("Illegal invocation").into());
        };
        if crate::state::state(cx.rt)?.doc.retired {
            // The channel of a window without a document reaches nothing.
            return Ok(object);
        }
        let realm = cx.realm();
        channels::open(&ports, id, place, (key, name), (object, realm, data));
        Ok(object)
    }

    fn name(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        Ok(channel_mut(cx.rt, this.object)?.name.clone())
    }

    /// <https://html.spec.whatwg.org/multipage/web-messaging.html#dom-broadcastchannel-postmessage>
    fn post_message(cx: &mut Cx<'_>, this: Platform, message: Value) -> b::Result<()> {
        let channel = channel_mut(cx.rt, this.object)?;
        let id = channel.id;
        if channel.closed {
            return Err(Exception::dom("InvalidStateError", "Channel is closed"));
        }
        let record = crate::structured::serialize(cx.rt, message)?;
        let origin = engine(cx.rt)?.origin_text();
        let ports = message_port::ports_of(cx.rt)?;
        Ok(channels::post(cx.rt, &ports, id, record, origin)?)
    }

    fn close(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        let channel = channel_mut(cx.rt, this.object)?;
        channel.closed = true;
        let (id, ports) = (channel.id, Rc::clone(&channel.ports));
        channels::close(&ports, id);
        Ok(())
    }
}
