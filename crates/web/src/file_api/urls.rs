//! The Blob URL store (File API "Blob URL store",
//! <https://w3c.github.io/FileAPI/#BlobURLStore>; ADR 0057 section 5): one for an agent of
//! the page and the workers that its documents made, so that each resolves the URLs of the
//! other (measured). Runtimes of other origins have a store of their own.
//!
//! The worker of a `data:` URL has an opaque origin of its own, but its URLs count in the
//! limits of the agent that made it. It gets a handle with another origin
//! ([`BlobUrlStore::with_own_origin`]): a handle sees only the URLs of its origin (Fetch
//! "scheme fetch" for `blob` and File API `revokeObjectURL` compare the origins). The text
//! of the URL does not tell: all opaque origins are `null` there.
//!
//! The store is shared by threads. Rules for its lock: no code holds it while it calls a
//! script, allocates in a script heap, charges steps, runs the time check or takes another
//! lock. The methods of [`BlobUrlStore`] keep the lock for themselves, and the entries
//! that they remove are dropped after it. A poisoned lock is used as it is.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::{BlobBytes, MAX_BLOB_URL_BYTES, MAX_BLOB_URLS};
use crate::page_budget::{ByteCount, ByteShare};

/// The global object that made a URL: the runtime (its tag in the hub of the page, which
/// all threads of the page share) and the document in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UrlGlobal {
    pub(crate) runtime: u32,
    pub(crate) document: u32,
}

/// A Blob URL's entry: the bytes and the type.
#[derive(Debug)]
struct Entry {
    bytes: BlobBytes,
    kind: String,
    /// The bytes that the entry keeps alive ([`BlobBytes::backing_len`]),
    /// counted against [`MAX_BLOB_URL_BYTES`].
    charge: u64,
    global: UrlGlobal,
    /// [`BlobUrlStore::origin`] of the handle that added it.
    origin: u64,
}

/// The most bytes that the entries revoked in the current task keep alive.
const MAX_REVOKED_BYTES: u64 = 64 << 20;

/// The most entries revoked in the current task that the store keeps. Empty and tiny blobs
/// charge almost no bytes, so a loop of `createObjectURL` and `revokeObjectURL` needs this
/// bound too (a worker's revocations stay until the page's next task).
const MAX_REVOKED_ENTRIES: usize = 4096;

/// An entry that a script revoked in the current task ([`BlobUrlStore::end_of_task`]).
#[derive(Debug)]
struct Revoked {
    url: String,
    bytes: BlobBytes,
    kind: String,
    origin: u64,
}

#[derive(Debug, Default)]
struct Urls {
    entries: HashMap<String, Entry>,
    /// The entries revoked since the last task began, for the style sheets that the engine
    /// starts at the end of the task (`link` elements fetch at once in Chromium, so a URL
    /// that the same task revokes still loads: measured, `sheet-revoke` of
    /// `tools/probes/blob-urls.json`). At most [`MAX_REVOKED_BYTES`] and
    /// [`MAX_REVOKED_ENTRIES`].
    revoked: Vec<Revoked>,
    revoked_bytes: u64,
    /// The URLs of `MediaSource` objects (Media Source Extensions,
    /// `media_source.rs`): the id of the source. A request of one is a
    /// network error. The sources belong to the page's runtime.
    sources: HashMap<String, u64>,
    bytes: ByteShare,
    /// The last number of an origin ([`BlobUrlStore::with_own_origin`]).
    last_origin: u64,
}

impl Urls {
    fn is_full(&self) -> bool {
        self.entries.len() + self.sources.len() >= MAX_BLOB_URLS
    }
}

/// The Blob URLs of an agent: a handle, which a worker of the agent can have on its
/// thread.
#[derive(Clone, Debug, Default)]
pub struct BlobUrlStore {
    urls: Arc<Mutex<Urls>>,
    /// The number of the origin whose URLs the handle sees: 0 for the agent's.
    origin: u64,
}

/// The URL without its fragment.
fn without_fragment(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}

impl BlobUrlStore {
    /// An empty store whose bytes count in `page`, the count of a group of runtimes.
    pub(crate) fn in_page(page: &ByteCount) -> BlobUrlStore {
        BlobUrlStore {
            urls: Arc::new(Mutex::new(Urls {
                bytes: ByteShare::new(page),
                ..Urls::default()
            })),
            origin: 0,
        }
    }

    /// A handle of the store with a new origin: it sees no URL of the others, and they see
    /// none of its URLs.
    pub(crate) fn with_own_origin(&self) -> BlobUrlStore {
        let origin = {
            let mut urls = self.lock();
            urls.last_origin += 1;
            urls.last_origin
        };
        BlobUrlStore {
            urls: Arc::clone(&self.urls),
            origin,
        }
    }

    /// True if the lock is not held now, by any thread.
    #[cfg(test)]
    pub(crate) fn is_unlocked(&self) -> bool {
        self.urls.try_lock().is_ok()
    }

    fn lock(&self) -> MutexGuard<'_, Urls> {
        self.urls.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds the URL `url` of a blob of `global`; false when the store is full.
    pub(crate) fn add(
        &self,
        url: String,
        bytes: BlobBytes,
        kind: String,
        global: UrlGlobal,
    ) -> bool {
        let charge = bytes.backing_len();
        let entry = Entry {
            bytes,
            kind,
            charge,
            global,
            origin: self.origin,
        };
        let mut urls = self.lock();
        if urls.is_full() || !urls.bytes.try_add(charge, MAX_BLOB_URL_BYTES) {
            return false;
        }
        // A UUID does not come twice.
        urls.entries.insert(url, entry);
        true
    }

    /// The content and the type of the blob that `url` names, for a download.
    pub fn content(&self, url: &str) -> Option<(Vec<u8>, String)> {
        let (bytes, kind) = self.get(url)?;
        Some((bytes.to_vec(), kind))
    }

    /// What `url` names, for a request that a document makes for itself (an image, a
    /// script, a style sheet), if `fits` takes its length. Without a copy if the blob is a
    /// whole vector.
    ///
    /// With `revoked` the answer also names a URL that a script revoked in this task (a style
    /// sheet).
    pub fn body(
        &self,
        url: &str,
        revoked: bool,
        fits: impl FnOnce(u64) -> bool,
    ) -> Option<swb_net::BlobBody> {
        let (bytes, content_type) = self
            .get(url)
            .or_else(|| revoked.then(|| self.get_revoked(url)).flatten())?;
        fits(bytes.len()).then(|| swb_net::BlobBody {
            bytes: bytes.shared(),
            content_type,
        })
    }

    /// The bytes and the type of the entry for `url`.
    pub(crate) fn get(&self, url: &str) -> Option<(BlobBytes, String)> {
        self.lock()
            .entries
            .get(without_fragment(url))
            .filter(|e| e.origin == self.origin)
            .map(|e| (e.bytes.clone(), e.kind.clone()))
    }

    /// The bytes and the type of the entry for `url` that a script revoked in this task.
    fn get_revoked(&self, url: &str) -> Option<(BlobBytes, String)> {
        let url = without_fragment(url);
        let urls = self.lock();
        let entry = urls
            .revoked
            .iter()
            .find(|e| e.url == url && e.origin == self.origin)?;
        Some((entry.bytes.clone(), entry.kind.clone()))
    }

    /// Forgets the URLs that scripts revoked in earlier tasks ([`Urls::revoked`]). The runtime
    /// calls it when a task begins.
    pub(crate) fn end_of_task(&self) {
        let revoked = {
            let mut urls = self.lock();
            urls.revoked_bytes = 0;
            std::mem::take(&mut urls.revoked)
        };
        drop(revoked);
    }

    /// Removes the URL `url` of a blob, whichever global of the origin made it.
    pub(crate) fn revoke(&self, url: &str) {
        let url = without_fragment(url);
        let removed = {
            let mut urls = self.lock();
            let own = urls
                .entries
                .get(url)
                .is_some_and(|e| e.origin == self.origin);
            let removed = own.then(|| urls.entries.remove(url)).flatten();
            if let Some(entry) = &removed {
                urls.bytes.remove(entry.charge);
                if urls.revoked.len() < MAX_REVOKED_ENTRIES
                    && urls.revoked_bytes.saturating_add(entry.charge) <= MAX_REVOKED_BYTES
                {
                    urls.revoked_bytes += entry.charge;
                    urls.revoked.push(Revoked {
                        url: url.to_owned(),
                        bytes: entry.bytes.clone(),
                        kind: entry.kind.clone(),
                        origin: entry.origin,
                    });
                }
            }
            removed
        };
        drop(removed);
    }

    /// Removes the URLs that `global` made: it ends (File API "unloading document cleanup
    /// steps", for a worker its end). The page does not call it for its documents: their
    /// URLs stay as long as the runtime.
    pub(crate) fn remove_global(&self, global: UrlGlobal) {
        let removed: Vec<(String, Entry)> = {
            let mut urls = self.lock();
            let removed: Vec<_> = urls
                .entries
                .extract_if(|_, entry| entry.global == global)
                .collect();
            for (_, entry) in &removed {
                urls.bytes.remove(entry.charge);
            }
            removed
        };
        drop(removed);
    }

    /// Adds the URL `url` of the `MediaSource` `id`; false when the store
    /// is full.
    pub(crate) fn add_source(&self, url: String, id: u64) -> bool {
        let mut urls = self.lock();
        if urls.is_full() {
            return false;
        }
        urls.sources.insert(url, id);
        true
    }

    /// Removes the URL `url` if it is a `MediaSource`'s: its id.
    pub(crate) fn remove_source(&self, url: &str) -> Option<u64> {
        self.lock().sources.remove(without_fragment(url))
    }

    /// True if a URL of the `MediaSource` `id` is in the store.
    pub(crate) fn has_source(&self, id: u64) -> bool {
        self.lock().sources.values().any(|&s| s == id)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;
    use std::sync::atomic::Ordering::Relaxed;
    use std::thread;

    use super::*;

    const PAGE: UrlGlobal = UrlGlobal {
        runtime: 0,
        document: 0,
    };
    const WORKER: UrlGlobal = UrlGlobal {
        runtime: 1,
        document: 0,
    };

    fn blob(text: &str) -> BlobBytes {
        BlobBytes::from_vec(text.as_bytes().to_vec())
    }

    fn add(store: &BlobUrlStore, url: &str, text: &str, global: UrlGlobal) -> bool {
        store.add(url.to_owned(), blob(text), "text/plain".to_owned(), global)
    }

    #[test]
    fn a_style_sheet_finds_the_urls_that_the_task_revoked() {
        let page = ByteCount::default();
        let store = BlobUrlStore::in_page(&page);
        assert!(add(&store, "blob:a/1", "p { }", PAGE));
        let body = |store: &BlobUrlStore, revoked: bool| {
            store.body("blob:a/1#f", revoked, |_| true).map(|b| b.bytes)
        };
        assert!(body(&store, false).is_some());
        store.revoke("blob:a/1");
        // The entry is gone for everything but a style sheet of the same task.
        assert!(body(&store, false).is_none());
        assert_eq!(&**body(&store, true).unwrap(), b"p { }");
        // The bytes count as free: the store holds none.
        assert_eq!(page.load(Relaxed), 0);
        store.end_of_task();
        assert!(body(&store, true).is_none());
        // `fits` can refuse.
        assert!(add(&store, "blob:a/1", "p { }", PAGE));
        assert!(store.body("blob:a/1", false, |_| false).is_none());
    }

    #[test]
    fn the_revoked_urls_of_a_task_have_a_bound() {
        let page = ByteCount::default();
        let store = BlobUrlStore::in_page(&page);
        let big = BlobBytes::from_vec(vec![0; 40 << 20]);
        for name in ["blob:a/1", "blob:a/2"] {
            assert!(store.add(name.to_owned(), big.clone(), String::new(), PAGE));
            store.revoke(name);
        }
        // Two blobs of 40 MiB do not both fit in 64 MiB.
        assert!(store.body("blob:a/1", true, |_| true).is_some());
        assert!(store.body("blob:a/2", true, |_| true).is_none());
        // Tiny blobs: the count is the bound.
        store.end_of_task();
        let tiny = BlobBytes::from_vec(vec![b'x']);
        for n in 0..MAX_REVOKED_ENTRIES + 10 {
            let name = format!("blob:a/t{n}");
            assert!(store.add(name.clone(), tiny.clone(), String::new(), PAGE));
            store.revoke(&name);
        }
        assert_eq!(store.lock().revoked.len(), MAX_REVOKED_ENTRIES);
        let last = format!("blob:a/t{}", MAX_REVOKED_ENTRIES - 1);
        assert!(store.body(&last, true, |_| true).is_some());
        let dropped = format!("blob:a/t{MAX_REVOKED_ENTRIES}");
        assert!(store.body(&dropped, true, |_| true).is_none());
    }

    #[test]
    fn the_urls_of_a_global_go_with_it_and_give_their_bytes_back() {
        let page = ByteCount::default();
        let store = BlobUrlStore::in_page(&page);
        assert!(add(&store, "blob:a/1", "page", PAGE));
        assert!(add(&store, "blob:a/2", "worker", WORKER));
        assert!(add(
            &store,
            "blob:a/3",
            "frame",
            UrlGlobal {
                document: 1,
                ..PAGE
            }
        ));
        assert_eq!(page.load(Relaxed), 15);
        store.remove_global(WORKER);
        assert_eq!(page.load(Relaxed), 9);
        assert!(store.get("blob:a/2").is_none());
        assert_eq!(store.get("blob:a/1#x").unwrap().0.to_vec(), b"page");
        assert!(store.get("blob:a/3").is_some());
        store.revoke("blob:a/1#y");
        store.revoke("blob:a/1");
        assert_eq!(page.load(Relaxed), 5);
        drop(store);
        assert_eq!(page.load(Relaxed), 0);
    }

    /// Handles with different origins do not see the URLs of each other, whatever the text of
    /// the URL is, and count together.
    #[test]
    fn a_handle_sees_the_urls_of_its_origin() {
        let page = ByteCount::default();
        let agent = BlobUrlStore::in_page(&page);
        let (one, two) = (agent.with_own_origin(), agent.with_own_origin());
        let handles = [&agent, &one, &two, &one.with_own_origin()];
        for (i, store) in handles.iter().enumerate() {
            assert!(add(store, &format!("blob:null/{i}"), "text", WORKER));
        }
        for (i, store) in handles.iter().enumerate() {
            for url in 0..handles.len() {
                let url = format!("blob:null/{url}");
                let own = url.ends_with(&i.to_string());
                assert_eq!(store.get(&url).is_some(), own);
                assert_eq!(BlobUrlStore::clone(store).get(&url).is_some(), own);
                if !own {
                    store.revoke(&url);
                }
            }
        }
        assert_eq!(page.load(Relaxed), 16);
        one.revoke("blob:null/1");
        assert_eq!(page.load(Relaxed), 12);
        agent.remove_global(WORKER);
        assert_eq!(page.load(Relaxed), 0);
    }

    #[test]
    fn a_full_store_takes_no_url_and_counts_the_sources() {
        let store = BlobUrlStore::default();
        for i in 1..MAX_BLOB_URLS {
            assert!(add(&store, &i.to_string(), "", PAGE));
        }
        assert!(store.add_source("s".to_owned(), 7));
        assert!(!store.add_source("t".to_owned(), 8));
        assert!(!add(&store, "0", "", PAGE));
        assert!(store.has_source(7) && !store.has_source(8));
        assert_eq!(store.remove_source("s#f"), Some(7));
        assert!(add(&store, "0", "", PAGE));
        let big = BlobUrlStore::default();
        let bytes = BlobBytes::from_vec(vec![0; 64 << 20]);
        for i in 0..4 {
            assert!(big.add(i.to_string(), bytes.clone(), String::new(), PAGE));
        }
        assert!(!big.add("4".to_owned(), blob("x"), String::new(), PAGE));
        big.revoke("0");
        assert!(big.add("4".to_owned(), blob("x"), String::new(), PAGE));
    }

    /// Two threads make URLs, read and revoke those of the other at the same time.
    #[test]
    fn two_threads_make_read_and_revoke_urls() {
        const ROUNDS: usize = 500;
        let page = ByteCount::default();
        let store = BlobUrlStore::in_page(&page);
        let turn = Barrier::new(2);
        thread::scope(|scope| {
            for (me, global, other) in [(0, PAGE, 1), (1, WORKER, 0)] {
                let (store, turn) = (store.clone(), &turn);
                scope.spawn(move || {
                    for round in 0..ROUNDS {
                        let text = format!("{me}-{round}");
                        turn.wait();
                        assert!(add(&store, &text, &text, global));
                        turn.wait();
                        // Both read the URL of the other and revoke both.
                        let theirs = format!("{other}-{round}");
                        let seen = store.get(&theirs);
                        store.revoke(&text);
                        if let Some((bytes, kind)) = seen {
                            assert_eq!(bytes.to_vec(), theirs.as_bytes());
                            assert_eq!(kind, "text/plain");
                        }
                        store.revoke(&theirs);
                        assert!(store.get(&text).is_none() && store.get(&theirs).is_none());
                        assert!(add(&store, &format!("kept-{text}"), "kept", global));
                    }
                });
            }
        });
        assert_eq!(page.load(Relaxed), 2 * ROUNDS as u64 * 4);
        store.remove_global(PAGE);
        assert_eq!(page.load(Relaxed), ROUNDS as u64 * 4);
        store.remove_global(WORKER);
        assert_eq!(page.load(Relaxed), 0);
    }
}
