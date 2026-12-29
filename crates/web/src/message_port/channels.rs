//! The entries of the `BroadcastChannel` objects in the port hub, and the group of the hubs
//! of several pages (`crate::broadcast_channel`; ADR 0072 section 9, ADR 0165 section 6).
//!
//! A channel is an [`Entry`] without a partner. [`Channels`] finds the entries of a storage
//! key and a name, in the order of their creation (the ids grow). A message is one record
//! that the queues of all receivers share; each receiver's place in the budget of the sender
//! counts it whole, because each deserializes it.
//!
//! **Several hubs.** The pages of one process can be in a [`BroadcastGroup`]. The rule of
//! the locks of the hub holds here too: no code has two of them. A post takes the list of
//! the hubs under the lock of the group, then works on one hub after the other.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use swb_js::{Gc, Generic, Object, Runtime, VmResult};

use super::hub::{Content, Entry, Message, PortHub, PortPlace, Pump, Registry, RuntimeTag};
use super::worker_ends::Role;
use super::{PortMail, PortObject, Ports, make_room, queue_pump};
use crate::bindings::{self as b, Cx};
use crate::structured::Serialized;

/// The storage key and the name of a channel.
pub(crate) type ChannelKey = (Arc<str>, String);

/// The channels of a hub.
#[derive(Debug, Default)]
pub(super) struct Channels(HashMap<Arc<ChannelKey>, BTreeSet<u64>>);

impl Channels {
    fn insert(&mut self, key: &Arc<ChannelKey>, id: u64) {
        self.0.entry(Arc::clone(key)).or_default().insert(id);
    }

    /// The channel `id` closed.
    pub(super) fn remove(&mut self, key: &Arc<ChannelKey>, id: u64) {
        if let Some(ids) = self.0.get_mut(key) {
            ids.remove(&id);
            if ids.is_empty() {
                self.0.remove(key);
            }
        }
    }

    fn ids(&self, key: &ChannelKey) -> Vec<u64> {
        let ids = self.0.get(key).map(|ids| ids.iter().copied());
        ids.into_iter().flatten().collect()
    }
}

/// A message to the channels of a name.
#[derive(Debug)]
pub(super) struct Broadcast {
    pub(super) record: Serialized,
    /// The origin of the sender.
    pub(super) origin: String,
}

/// The pages whose `BroadcastChannel`s reach each other: those of all tabs. Without a group
/// a page is alone.
#[derive(Clone, Debug, Default)]
pub struct BroadcastGroup(Arc<Mutex<Vec<Weak<PortHub>>>>);

impl BroadcastGroup {
    /// `hub` joins the group.
    pub(crate) fn join(&self, hub: &Arc<PortHub>) {
        if hub.set_group(self) {
            let mut hubs = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            hubs.retain(|hub| hub.strong_count() > 0);
            hubs.push(Arc::downgrade(hub));
        }
    }

    /// The other hubs of the group.
    fn others(&self, own: &Arc<PortHub>) -> Vec<Arc<PortHub>> {
        // Collected first: the last reference to a hub must not go under the lock.
        let hubs: Vec<_> = {
            let hubs = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            hubs.iter().filter_map(Weak::upgrade).collect()
        };
        let other = |hub: &Arc<PortHub>| !Arc::ptr_eq(hub, own);
        hubs.into_iter().filter(other).collect()
    }
}

/// A place in the budget for a new channel, which counts as a port.
pub(crate) fn make_place(cx: &mut Cx<'_>, ports: &Rc<Ports>) -> b::Result<ChannelPlace> {
    let [place] = make_room(cx, ports, "BroadcastChannel")?;
    Ok(ChannelPlace(place))
}

/// See [`make_place`].
#[derive(Debug)]
pub(crate) struct ChannelPlace(PortPlace);

pub(crate) fn fresh_id(ports: &Ports) -> u64 {
    ports.hub.registry().fresh_id()
}

/// Opens the channel `id` of the runtime of `ports`: its object, realm and data.
pub(crate) fn open(
    ports: &Ports,
    id: u64,
    place: ChannelPlace,
    key: ChannelKey,
    (object, realm, data): (Gc<Object>, u32, Gc<Generic>),
) {
    ports
        .hub
        .registry()
        .insert_channel(id, ports.tag, place.0, Arc::new(key));
    let role = Role::Broadcast { data };
    ports.objects.borrow_mut().insert(
        id,
        PortObject {
            object,
            realm,
            role,
        },
    );
}

/// `close()`: the messages that wait go too.
pub(crate) fn close(ports: &Ports, id: u64) {
    ports.objects.borrow_mut().remove(&id);
    ports.hub.reap();
    ports.hub.registry().remove(id);
}

/// The collector frees the object of the channel `id`.
pub(crate) fn collected(ports: &Ports, id: u64) {
    // The table is not borrowed while the collector runs.
    if let Ok(mut objects) = ports.objects.try_borrow_mut() {
        objects.remove(&id);
    }
    ports.hub.doom(&[id]);
}

/// Sends `record` from the channel `from` to all others of its key and name. A channel whose
/// window lost its document sends nothing.
pub(crate) fn post(
    rt: &mut Runtime,
    ports: &Ports,
    from: u64,
    record: Serialized,
    origin: String,
) -> VmResult<()> {
    ports.hub.reap();
    let Some(key) = ports.hub.registry().channel_key(from) else {
        return Ok(());
    };
    let bytes = record.message_bytes();
    let broadcast = Arc::new(Broadcast { record, origin });
    for pump in send(ports, &ports.hub, &key, from, &broadcast, bytes) {
        queue_pump(rt, ports, Some(pump))?;
    }
    let others = ports.hub.group().map(|group| group.others(&ports.hub));
    for hub in others.into_iter().flatten() {
        hub.reap();
        // The ids of another hub have nothing to do with `from`; 0 is no id.
        for pump in send(ports, &hub, &key, 0, &broadcast, bytes) {
            // The clocks of two pages differ: the message is due when it arrives.
            let mail = PortMail {
                home: pump.home,
                id: pump.id,
                due: 0.0,
            };
            match pump.mailbox {
                Some(mailbox) => mailbox.deliver(mail),
                None => hub.mail_to_page(mail),
            }
        }
    }
    Ok(())
}

/// Puts `broadcast` into the queues of the channels `key` of `hub`, except `from`; the tasks
/// that they want. Every receiver of the hub gets it or none does: if the budget cannot hold a copy for
/// each, the charges taken so far go back and the message is dropped (ADR 0072 section 9).
fn send(
    ports: &Ports,
    hub: &PortHub,
    key: &ChannelKey,
    from: u64,
    broadcast: &Arc<Broadcast>,
    bytes: usize,
) -> Vec<Pump> {
    let mut registry = hub.registry();
    let receivers: Vec<u64> = registry
        .channels
        .ids(key)
        .into_iter()
        .filter(|&id| id != from)
        .collect();
    let mut charges = Vec::with_capacity(receivers.len());
    for _ in &receivers {
        let Some(charge) = ports.admit(bytes) else {
            return Vec::new();
        };
        charges.push(charge);
    }
    let mut pumps = Vec::new();
    for (id, charge) in receivers.into_iter().zip(charges) {
        let content = Content::Broadcast(Arc::clone(broadcast));
        pumps.extend(registry.give(id, Message { content, charge }));
    }
    pumps
}

impl Registry {
    fn insert_channel(
        &mut self,
        id: u64,
        home: RuntimeTag,
        place: PortPlace,
        key: Arc<ChannelKey>,
    ) {
        self.channels.insert(&key, id);
        let mut entry = Entry::new(home, None, place);
        entry.enabled = true;
        entry.task_for_each = true;
        entry.channel = Some(key);
        self.entries.insert(id, entry);
    }

    fn channel_key(&self, id: u64) -> Option<Arc<ChannelKey>> {
        self.entries.get(&id)?.channel.clone()
    }

    /// The message waits in the queue of `id`; the task for it.
    fn give(&mut self, id: u64, message: Message) -> Option<Pump> {
        self.entries.get_mut(&id)?.queue.push_back(message);
        self.want_pump(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message_port::hub::MessageBudget;

    fn key(origin: &str, name: &str) -> Arc<ChannelKey> {
        Arc::new((Arc::from(origin), name.to_owned()))
    }

    /// A registry with channels `ids` of the key `key`, made by the runtime 7.
    fn registry_with(
        budget: &Arc<MessageBudget>,
        channels: &[(u64, &Arc<ChannelKey>)],
    ) -> Registry {
        let mut registry = Registry::default();
        for (id, key) in channels {
            let [place] = budget.admit_ports::<1>().unwrap();
            registry.insert_channel(*id, 7, place, Arc::clone(key));
        }
        registry
    }

    #[test]
    fn channels_are_found_by_key_and_name_in_the_order_of_their_ids() {
        let budget: Arc<MessageBudget> = Arc::default();
        let (a, b, other_name, other_origin) = (
            key("http://a.test", "x"),
            key("http://a.test", "x"),
            key("http://a.test", "y"),
            key("http://b.test", "x"),
        );
        let registry = registry_with(
            &budget,
            &[(9, &a), (3, &b), (5, &other_name), (6, &other_origin)],
        );
        assert_eq!(registry.channels.ids(&a), [3, 9]);
        assert_eq!(registry.channels.ids(&other_name), [5]);
        assert_eq!(registry.channels.ids(&other_origin), [6]);
        // An opaque origin has a key of its own.
        let own = (crate::broadcast_channel::own_key(), "x".to_owned());
        assert_eq!(registry.channels.ids(&own), Vec::<u64>::new());
        assert_ne!(
            crate::broadcast_channel::own_key(),
            crate::broadcast_channel::own_key()
        );
        assert_eq!(budget.ports(), 4);
    }

    #[test]
    fn a_removed_channel_leaves_no_entry_and_gives_its_place_back() {
        let budget: Arc<MessageBudget> = Arc::default();
        let a = key("http://a.test", "x");
        let mut registry = registry_with(&budget, &[(1, &a), (2, &a)]);
        registry.remove(1);
        assert_eq!(registry.channels.ids(&a), [2]);
        assert_eq!(budget.ports(), 1);
        registry.remove(2);
        assert_eq!(registry.channels.ids(&a), Vec::<u64>::new());
        assert!(registry.channels.0.is_empty());
        assert_eq!(budget.ports(), 0);
    }
}
