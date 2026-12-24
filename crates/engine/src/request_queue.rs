//! Which requests of scripts run, and which wait (`fetch()`, `XMLHttpRequest`, the scripts of
//! workers; ADR 0028 section 16, ADR 0057 section 5).
//!
//! Each document has a [`RequestQueue`] for its calls (`document/api_fetches.rs`), and all
//! workers of a page share one (`workers/network.rs`), behind a lock. The queue only decides:
//! its owner gives the requests of [`RequestQueue::next`] to the loader, and tells the queue
//! when a place is free.
//!
//! - **Memory.** Each request takes a [`Reservation`] of the queue's [`ByteBudget`] for its
//!   URL, headers and body, which goes on to the response (`swb_net::ByteBudget`). A request
//!   that does not fit is refused.
//! - **Places.** At most [`QueueLimits::places`] requests run, and at most
//!   [`QueueLimits::per_host`] to one host, so that a server that never answers does not take
//!   all places of a document.
//! - **Order.** The requests of one client (a worker; a document has one client) wait in the
//!   order of their ids, behind the one that its thread waits for (`urgent`). The first
//!   [`QUEUE_SCAN`] of them are looked at for a request to a host with a free place. The clients
//!   take turns, so one with thousands of requests does not keep the others from the network.
//! - **Number.** At most [`QueueLimits::waiting`] requests wait. Past that limit a client with
//!   fewer than [`QueueLimits::own_waiting`] can still add one, and an urgent one always waits
//!   (a thread waits for one at a time): so one client cannot fill the queue for the others.

use std::collections::{BTreeMap, HashMap};
use std::ops::Bound;
use std::sync::Arc;

use swb_net::{API_WORKERS, ByteBudget, Request, Reservation, Url};
use thiserror::Error;

/// The bytes outside the script heap that the requests and the responses of one queue may hold
/// (waiting, running, and read but not delivered).
pub(crate) const API_BUDGET: usize = 256 << 20;

/// How many of the waiting requests of a client are looked at for one with a free place at
/// its host.
const QUEUE_SCAN: usize = 256;

/// The limits of a queue.
#[derive(Clone, Copy, Debug)]
pub(crate) struct QueueLimits {
    /// The requests that run at once.
    pub(crate) places: usize,
    /// The requests to one host that run at once.
    pub(crate) per_host: usize,
    /// The requests that wait.
    pub(crate) waiting: usize,
    /// The requests that each client may have in the queue in spite of `waiting`.
    pub(crate) own_waiting: usize,
}

/// The limits of the calls of a document: all threads of the loader's pool for them, six
/// connections per host as in Chromium.
pub(crate) const DOCUMENT_LIMITS: QueueLimits = QueueLimits {
    places: API_WORKERS,
    per_host: 6,
    waiting: 16_384,
    own_waiting: 0,
};

/// The limits of all workers of a page together: half of the threads, so that workers that
/// wait for a silent server do not stop the calls of the page.
pub(crate) const WORKER_LIMITS: QueueLimits = QueueLimits {
    places: API_WORKERS / 2,
    per_host: API_WORKERS / 2,
    waiting: 16_384,
    own_waiting: 128,
};

/// Why a queue does not take a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub(crate) enum Refused {
    #[error("the fetch() requests hold {used} of {limit} bytes, one of {bytes} bytes does not fit")]
    Memory {
        used: usize,
        limit: usize,
        bytes: usize,
    },
    #[error("too many fetch() requests wait ({waiting})")]
    Full {
        waiting: usize,
        /// True for the first one since the queue was empty.
        first: bool,
    },
}

impl Refused {
    /// Writes it to the log: a warning, but only the first one of a queue that stays full (a
    /// script can ask in a loop). `url` is [`shown`].
    pub(crate) fn log(self, url: &str) {
        match self {
            Refused::Full { first: false, .. } => log::debug!("{url}: {self}"),
            _ => log::warn!("{url}: {self}"),
        }
    }
}

/// The start of `url`, for the log: a `data:` URL can be long.
pub(crate) fn shown(url: &Url) -> String {
    url.as_str().chars().take(120).collect()
}

/// A request that waits, with what its owner needs to start it.
#[derive(Debug)]
pub(crate) struct Waiting<T> {
    request: Request,
    host: String,
    with: T,
}

/// A request that has a place now.
#[derive(Debug)]
pub(crate) struct Next<T> {
    pub(crate) client: u64,
    pub(crate) id: u64,
    pub(crate) host: String,
    pub(crate) request: Request,
    pub(crate) with: T,
}

/// The waiting requests of a client, the urgent ones first, then by id.
type Lane<T> = BTreeMap<(Rank, u64), Waiting<T>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Urgent,
    Normal,
}

/// See the module comment.
#[derive(Debug)]
pub(crate) struct RequestQueue<T> {
    limits: QueueLimits,
    budget: Arc<ByteBudget>,
    /// The requests with a place, and those of each host.
    places: usize,
    places_by_host: HashMap<String, usize>,
    /// By client; no lane is empty.
    lanes: BTreeMap<u64, Lane<T>>,
    waiting: usize,
    /// The client that got the last place.
    last_client: u64,
    warned_full: bool,
}

impl<T> RequestQueue<T> {
    pub(crate) fn new(limits: QueueLimits) -> RequestQueue<T> {
        RequestQueue {
            limits,
            budget: ByteBudget::new(API_BUDGET),
            places: 0,
            places_by_host: HashMap::new(),
            lanes: BTreeMap::new(),
            waiting: 0,
            last_client: 0,
            warned_full: false,
        }
    }

    /// The number of requests with a place.
    pub(crate) fn places(&self) -> usize {
        self.places
    }

    /// The number of requests that wait.
    pub(crate) fn waiting(&self) -> usize {
        self.waiting
    }

    /// The bytes that the requests and their responses hold now.
    pub(crate) fn used_bytes(&self) -> usize {
        self.budget.used()
    }

    /// Gives `request` its reservation in the budget, for a request that does not wait in the
    /// queue.
    pub(crate) fn reserve(&self, request: &mut Request) -> Result<(), Refused> {
        let bytes = request_bytes(request);
        let reservation = Reservation::new(&self.budget, bytes).ok_or_else(|| Refused::Memory {
            used: self.budget.used(),
            limit: self.budget.limit(),
            bytes,
        })?;
        request.reservation = Some(reservation);
        Ok(())
    }

    /// Puts `request` of `client` into the queue, with its reservation. [`RequestQueue::next`]
    /// gives it back when it has a place, which can be at once.
    pub(crate) fn insert(
        &mut self,
        client: u64,
        id: u64,
        urgent: bool,
        mut request: Request,
        with: T,
    ) -> Result<(), Refused> {
        let own = self.lanes.get(&client).map_or(0, BTreeMap::len);
        if !urgent && self.waiting >= self.limits.waiting && own >= self.limits.own_waiting {
            return Err(Refused::Full {
                waiting: self.waiting,
                first: !std::mem::replace(&mut self.warned_full, true),
            });
        }
        self.reserve(&mut request)?;
        let rank = if urgent { Rank::Urgent } else { Rank::Normal };
        let host = host_key(&request);
        let waiting = Waiting {
            request,
            host,
            with,
        };
        self.lanes
            .entry(client)
            .or_default()
            .insert((rank, id), waiting);
        self.waiting += 1;
        Ok(())
    }

    /// The next request that can run; it has a place now. `None` if there is none or no place
    /// is free.
    pub(crate) fn next(&mut self) -> Option<Next<T>> {
        if self.places >= self.limits.places || self.waiting == 0 {
            return None;
        }
        // Each client in turn, from the one after the last.
        let after = (Bound::Excluded(self.last_client), Bound::Unbounded);
        let up_to = (Bound::Unbounded, Bound::Included(self.last_client));
        let (client, key) = self
            .lanes
            .range(after)
            .chain(self.lanes.range(up_to))
            .find_map(|(&client, lane)| {
                let can_run = |w: &Waiting<T>| self.host_places(&w.host) < self.limits.per_host;
                let mut first = lane.iter().take(QUEUE_SCAN);
                first
                    .find(|(_, w)| can_run(w))
                    .map(|(&key, _)| (client, key))
            })?;
        let Waiting {
            request,
            host,
            with,
        } = self.take(client, key)?;
        self.last_client = client;
        self.places += 1;
        *self.places_by_host.entry(host.clone()).or_insert(0) += 1;
        Some(Next {
            client,
            id: key.1,
            host,
            request,
            with,
        })
    }

    fn host_places(&self, host: &str) -> usize {
        self.places_by_host.get(host).copied().unwrap_or(0)
    }

    fn take(&mut self, client: u64, key: (Rank, u64)) -> Option<Waiting<T>> {
        let lane = self.lanes.get_mut(&client)?;
        let waiting = lane.remove(&key)?;
        if lane.is_empty() {
            self.lanes.remove(&client);
        }
        self.note_fewer(1);
        Some(waiting)
    }

    fn note_fewer(&mut self, count: usize) {
        self.waiting = self.waiting.saturating_sub(count);
        if self.waiting == 0 {
            self.warned_full = false;
        }
    }

    /// A request to `host` gave its place back.
    pub(crate) fn give_back(&mut self, host: &str) {
        self.places = self.places.saturating_sub(1);
        if let Some(count) = self.places_by_host.get_mut(host) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.places_by_host.remove(host);
            }
        }
    }

    /// Takes the request `id` out, if it waits. Its bytes return with the drop of the result.
    pub(crate) fn remove(&mut self, client: u64, id: u64) -> Option<Waiting<T>> {
        self.take(client, (Rank::Normal, id))
            .or_else(|| self.take(client, (Rank::Urgent, id)))
    }

    /// Takes all waiting requests of `client` out.
    pub(crate) fn remove_client(&mut self, client: u64) -> impl Drop + use<T> {
        let lane = self.lanes.remove(&client).unwrap_or_default();
        self.note_fewer(lane.len());
        lane
    }

    /// Forgets all requests, also those that run. The budget stays: the threads that still read
    /// a response hold their bytes until they let go.
    pub(crate) fn clear(&mut self) {
        self.lanes.clear();
        self.waiting = 0;
        self.warned_full = false;
        self.places = 0;
        self.places_by_host.clear();
    }
}

/// The bytes that a request holds: URL, headers and body.
fn request_bytes(request: &Request) -> usize {
    request.url.as_str().len()
        + request.body.as_ref().map_or(0, Vec::len)
        + request
            .headers
            .iter()
            .map(|(n, v)| n.len() + v.len() + 32)
            .sum::<usize>()
        + 256
}

/// The host and port of the request, the key of the per-host limit.
fn host_key(request: &Request) -> String {
    format!(
        "{}:{}",
        request.url.host_str().unwrap_or_default(),
        request.url.port_or_known_default().unwrap_or_default()
    )
}

#[cfg(test)]
mod tests {
    use swb_net::Destination;

    use super::*;

    fn request(host: &str) -> Request {
        let url = Url::parse(&format!("http://{host}/")).unwrap();
        Request::get(url, Destination::Other)
    }

    fn queue(waiting: usize, own_waiting: usize) -> RequestQueue<()> {
        RequestQueue::new(QueueLimits {
            places: 2,
            per_host: 2,
            waiting,
            own_waiting,
        })
    }

    /// Runs all requests one after the other and returns their clients and ids.
    fn run_all(queue: &mut RequestQueue<()>) -> Vec<(u64, u64)> {
        std::iter::from_fn(|| {
            let next = queue.next()?;
            queue.give_back(&next.host);
            Some((next.client, next.id))
        })
        .collect()
    }

    #[test]
    fn the_clients_take_turns_and_an_urgent_request_goes_first() {
        let mut queue = queue(100, 0);
        for id in 1..=4 {
            queue.insert(1, id, false, request("a"), ()).unwrap();
        }
        queue.insert(3, 5, false, request("a"), ()).unwrap();
        queue.insert(2, 6, false, request("a"), ()).unwrap();
        queue.insert(2, 7, false, request("a"), ()).unwrap();
        queue.insert(1, 8, true, request("a"), ()).unwrap();
        assert_eq!(queue.waiting(), 8);
        let order = run_all(&mut queue);
        assert_eq!(
            order,
            [
                (1, 8),
                (2, 6),
                (3, 5),
                (1, 1),
                (2, 7),
                (1, 2),
                (1, 3),
                (1, 4)
            ]
        );
        assert_eq!((queue.waiting(), queue.places()), (0, 0));
        assert_eq!(queue.used_bytes(), 0);
    }

    #[test]
    fn a_full_queue_still_takes_the_first_requests_of_a_client() {
        let mut queue = queue(3, 1);
        for id in 0..3 {
            queue.insert(1, id, false, request("a"), ()).unwrap();
        }
        let refused = |first| Err(Refused::Full { waiting: 3, first });
        assert_eq!(queue.insert(1, 3, false, request("a"), ()), refused(true));
        assert_eq!(queue.insert(1, 3, false, request("a"), ()), refused(false));
        queue.insert(2, 4, false, request("a"), ()).unwrap();
        assert!(queue.insert(2, 5, false, request("a"), ()).is_err());
        queue.insert(2, 5, true, request("a"), ()).unwrap();
        // The bytes of the refused ones are free.
        let used = queue.used_bytes();
        assert_eq!(used, 5 * request_bytes(&request("a")));
        assert!(queue.remove(2, 5).is_some() && queue.remove(2, 5).is_none());
        drop(queue.remove_client(1));
        assert_eq!(queue.waiting(), 1);
        assert_eq!(run_all(&mut queue), [(2, 4)]);
        assert_eq!(queue.used_bytes(), 0);
    }

    #[test]
    fn a_host_without_a_free_place_lets_the_others_pass() {
        let mut queue = RequestQueue::new(QueueLimits {
            places: 3,
            per_host: 1,
            waiting: 10,
            own_waiting: 0,
        });
        for (id, host) in ["a", "a", "b", "a"].into_iter().enumerate() {
            queue
                .insert(0, id as u64, false, request(host), ())
                .unwrap();
        }
        let started: Vec<u64> = std::iter::from_fn(|| queue.next().map(|n| n.id)).collect();
        assert_eq!(started, [0, 2]);
        queue.give_back("a:80");
        assert_eq!(queue.next().map(|n| n.id), Some(1));
        assert!(queue.next().is_none());
    }
}
