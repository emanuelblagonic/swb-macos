//! [`HttpCache`]: the private HTTP cache (RFC 9111) of a
//! [`NetworkFetcher`](crate::NetworkFetcher) (ADR 0072).
//!
//! - It works on one request and its response, below the redirects, the CORS
//!   check and the filters of [`crate::fetch_request`]: a stored response goes
//!   through the same checks as one from the network. The network part, with
//!   the validation, is `network/cached.rs`; the rules are in `policy.rs`.
//! - **Key**: the partition ([`Request::partition`], the site of the
//!   top-level document; a top-level document has its own site), whether the
//!   request carries credentials, and the URL without its fragment. One
//!   response per key; `Vary` is checked at the lookup. A response that no
//!   cookie took part in answers requests of the other credentials mode too
//!   (measured in Chromium).
//! - **Stored**: whole responses of `GET` requests that RFC 9111 allows,
//!   decoded, up to [`Limits::entry`]. Not the media of `video` and `audio`
//!   (they have their own block cache), ranges, event streams, downloads.
//! - **Memory**: the least recently used responses go when the sum of sizes
//!   passes [`Limits::memory`]. Every operation costs O(log n).
//! - **Disk** ([`HttpCache::open_disk`], `disk.rs`): what is stored is
//!   written to a folder too, and a response that is not in memory comes from
//!   there.
//! - A fetcher has no cache unless its owner gives it one
//!   ([`crate::NetworkFetcher::with_cache`]).
//!
//! <https://httpwg.org/specs/rfc9111.html>

mod disk;
mod memory;
pub(crate) mod policy;

use std::fmt;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use url::Url;

use self::disk::Disk;
use self::memory::Memory;
use crate::cookies::TimeSource;
use crate::headers::Headers;
use crate::request::{Destination, Request};
use crate::response::Response;
use crate::site::{same_site, site_text};

/// The limits of an [`HttpCache`], in bytes.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// All responses in memory.
    pub memory: usize,
    /// One response.
    pub entry: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            memory: 128 << 20,
            entry: 16 << 20,
        }
    }
}

/// A response in the cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stored {
    /// Without the fragment.
    pub(crate) url: Url,
    pub(crate) status: u16,
    /// Without `Set-Cookie`.
    pub(crate) headers: Headers,
    /// Decoded.
    pub(crate) body: Arc<Vec<u8>>,
    /// When the request was sent and when its response came, in seconds since
    /// the Unix epoch.
    pub(crate) request_time: u64,
    pub(crate) response_time: u64,
    /// See [`policy::vary_hash`].
    pub(crate) vary: Option<String>,
    /// The request had a cookie or `Authorization`, or the response set a
    /// cookie.
    pub(crate) personal: bool,
}

impl Stored {
    /// True if the response may answer at `now` without a question to the
    /// server.
    pub(crate) fn is_fresh(&self, now: u64) -> bool {
        let lifetime = policy::lifetime(self.status, &self.headers, self.response_time);
        lifetime > policy::age(&self.headers, self.request_time, self.response_time, now)
    }

    /// The response for `request`.
    pub(crate) fn response(&self, request: &Request) -> Response {
        Response {
            url: request.url.clone(),
            status: self.status,
            headers: self.headers.clone(),
            body: self.body.as_ref().clone(),
            redirected: false,
        }
    }

    /// The memory that it takes.
    fn cost(&self) -> usize {
        let headers: usize = self
            .headers
            .iter()
            .map(|(n, v)| n.len() + v.len() + 64)
            .sum();
        self.body.len() + headers + 2 * self.url.as_str().len() + 512
    }
}

/// True if a request with the headers `sent` tells the server who asks.
pub(crate) fn identifies_user(sent: &Headers) -> bool {
    sent.contains("cookie") || sent.contains("authorization")
}

/// The place of a response in the cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CacheKey {
    partition: Arc<str>,
    /// A document that another site asked for: the request has no
    /// `SameSite=Strict` cookies, so it must not get a response that they made
    /// (Chromium keeps such navigations apart too).
    cross_site: bool,
    credentials: bool,
    url: Url,
}

impl CacheKey {
    /// The key of `request`; `None` if the request has no place in the cache:
    /// it has no partition (an opaque origin, the browser's own requests).
    pub(crate) fn of(request: &Request) -> Option<CacheKey> {
        let partition = match request.destination {
            Destination::Document => site_text(&request.url.origin())?.into(),
            _ => Arc::clone(request.partition.as_ref()?),
        };
        let is_document = matches!(
            request.destination,
            Destination::Document | Destination::IFrame
        );
        let cross_site = is_document
            && request
                .initiator
                .as_ref()
                .is_some_and(|initiator| !same_site(initiator, &request.url.origin()));
        let mut url = request.url.clone();
        url.set_fragment(None);
        Some(CacheKey {
            partition,
            cross_site,
            credentials: request.sends_credentials(),
            url,
        })
    }

    pub(crate) fn url(&self) -> &Url {
        &self.url
    }

    /// The same resource for requests of the other credentials mode.
    fn other(&self) -> CacheKey {
        CacheKey {
            credentials: !self.credentials,
            ..self.clone()
        }
    }

    /// One string for each key. A space separates: neither a site nor a URL
    /// has one.
    fn text(&self) -> String {
        let credentials = if self.credentials { "c" } else { "o" };
        let site = if self.cross_site { "x" } else { "s" };
        format!("{} {credentials}{site} {}", self.partition, self.url)
    }
}

/// The cache: see the module comment. All its methods can be called from
/// several threads.
pub struct HttpCache {
    limits: Limits,
    memory: Mutex<Memory>,
    disk: OnceLock<Disk>,
    time: Option<TimeSource>,
}

impl HttpCache {
    /// An empty cache in memory.
    pub fn new(limits: Limits) -> HttpCache {
        HttpCache {
            limits,
            memory: Mutex::new(Memory::new(limits.memory)),
            disk: OnceLock::new(),
            time: None,
        }
    }

    /// The cache with another clock (seconds since the Unix epoch).
    #[must_use]
    pub fn with_time_source(mut self, time: TimeSource) -> HttpCache {
        self.time = Some(time);
        self
    }

    /// Keeps the responses in the folder `dir` too, which it makes, and takes
    /// what is there. Call it once. If the folder cannot be used, the cache
    /// stays in memory.
    pub fn open_disk(&self, dir: &Path) {
        match Disk::open(dir, self.limits.entry) {
            Ok(disk) => {
                if self.disk.set(disk).is_err() {
                    log::warn!("the HTTP cache has a folder already");
                }
            }
            Err(error) => log::warn!("no HTTP cache in {}: {error}", dir.display()),
        }
    }

    /// Waits until the folder has everything, at most for `time`: before the
    /// browser ends.
    pub fn flush(&self, time: Duration) {
        if let Some(disk) = self.disk.get() {
            disk.flush(time);
        }
    }

    /// Now, in seconds since the Unix epoch.
    pub(crate) fn now(&self) -> u64 {
        match &self.time {
            Some(time) => u64::try_from(time()).unwrap_or(0),
            None => SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| time.as_secs()),
        }
    }

    /// The most bytes of one body.
    pub(crate) fn largest_body(&self) -> usize {
        self.limits.entry
    }

    fn memory(&self) -> MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The stored response for a request with `key` that sends the headers
    /// `sent`; its freshness is the caller's to check.
    pub(crate) fn find(&self, key: &CacheKey, sent: &Headers) -> Option<Arc<Stored>> {
        let stored = self.get(key).or_else(|| {
            self.get(&key.other())
                .filter(|stored| !stored.personal && !identifies_user(sent))
        })?;
        (stored.vary == policy::vary_hash(&stored.headers, sent)).then_some(stored)
    }

    fn get(&self, key: &CacheKey) -> Option<Arc<Stored>> {
        let key = key.text();
        let changes = {
            let mut memory = self.memory();
            if let Some(stored) = memory.get(&key) {
                if let Some(disk) = self.disk.get() {
                    disk.touch(&key);
                }
                return Some(stored);
            }
            memory.changes()
        };
        let stored = self.disk.get()?.get(&key)?;
        let mut memory = self.memory();
        // Something else may be under the key by now, or nothing.
        if memory.changes() == changes {
            let cost = stored.cost();
            memory.insert(key, Arc::clone(&stored), cost);
        }
        Some(stored)
    }

    /// The number of clears so far, for [`HttpCache::store`].
    pub(crate) fn clears(&self) -> u64 {
        self.memory().clears
    }

    /// Stores `stored` under `key`, in the place of what was there. `clears`: the
    /// number of clears when its request began. If the user cleared the cache
    /// since then, nothing is stored: neither what was in flight nor an old
    /// response that a 304 confirms may come back.
    pub(crate) fn store(&self, key: &CacheKey, stored: Arc<Stored>, clears: u64) {
        if stored.body.len() > self.limits.entry {
            self.remove(key);
            return;
        }
        let cost = stored.cost();
        let text = key.text();
        // Under the lock, so that both parts see the changes in one order.
        let mut memory = self.memory();
        if memory.clears != clears {
            return;
        }
        if let Some(disk) = self.disk.get() {
            disk.put(&text, Arc::clone(&stored));
        }
        memory.insert(text, stored, cost);
        memory.note_change();
    }

    /// Forgets the response under `key`.
    pub(crate) fn remove(&self, key: &CacheKey) {
        let text = key.text();
        let mut memory = self.memory();
        if let Some(disk) = self.disk.get() {
            disk.remove(&text);
        }
        memory.remove(&text);
        memory.note_change();
    }

    /// A request changed the resource of `key`: all its responses in the
    /// partition go.
    ///
    /// <https://httpwg.org/specs/rfc9111.html#invalidation>
    pub(crate) fn invalidate(&self, key: &CacheKey) {
        for cross_site in [false, true] {
            let key = CacheKey {
                cross_site,
                ..key.clone()
            };
            self.remove(&key);
            self.remove(&key.other());
        }
    }

    /// Forgets everything. The thread of the disk removes the files, and until
    /// then nothing comes from there.
    pub fn clear(&self) {
        let mut memory = self.memory();
        if let Some(disk) = self.disk.get() {
            disk.clear();
        }
        memory.clear();
    }

    /// The number of responses in memory and the bytes that they take.
    pub fn memory_use(&self) -> (usize, usize) {
        self.memory().size()
    }
}

impl fmt::Debug for HttpCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (entries, bytes) = self.memory_use();
        f.debug_struct("HttpCache")
            .field("limits", &self.limits)
            .field("entries", &entries)
            .field("bytes", &bytes)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests;
