//! [`Incoming`]: the body of a `fetch()` response that arrives in parts
//! (ADR 0058 section 5, M22 step 6).
//!
//! The thread of the loader that reads the body and the script runtime
//! that reads it share an `Incoming`: a buffer of parts behind a lock, with
//! a condition variable on which the thread waits for room.
//!
//! - **Readers.** Each owner of the body (the `Response`, a clone, its
//!   stream, a read that waits) has a *cursor*: its position in the body.
//!   The parts stay until the last cursor has passed them. When the last
//!   cursor goes, the body is cancelled: the thread stops at its next part.
//! - **Modes.** *Collect* (the start): the thread reads on without waiting.
//!   *Stream* ([`Incoming::want_stream`], the first read of `body`): the
//!   thread waits when more than [`STREAM_HIGH`] bytes are in the buffer and
//!   goes on when they are down to [`STREAM_LOW`]. The switch runs the
//!   thread's stream hook (the loader moves the thread out of its pool at
//!   once, also while it is in a blocking read). A body with two readers
//!   (a clone) stays in collect mode for good ([`Incoming::pin_collect`]),
//!   and so does one whose thread found no place to wait.
//! - **Memory.** The parts count in the [`Reservation`] of the request (the
//!   document's budget). A part that does not fit fails the body.
//! - **Wake-ups.** A new part, the end and a failure set the flag `news`;
//!   the first such change since the runtime looked signals the
//!   [`BodyWake`] of the runtime, which wakes its loop once
//!   ([`BodyWake::take`]). The runtime then asks each body for its news
//!   ([`Incoming::take_news`]).
//! - **Virtual time** (ADR 0058 section 5): the runtime puts the whole body
//!   in at once ([`Incoming::stage`]) and shows it to the readers 64 KiB at
//!   a time ([`Incoming::reveal`]), one task each.
//!
//! **Locks.** The lock of an `Incoming` is held for one look or change of
//! its state. No code takes another lock under it, calls the wake-up
//! function or a hook under it, or waits under it except the
//! thread in [`Incoming::wait_for_room`] (a condition variable wait, which
//! releases it). The runtime never waits for the thread.

use std::collections::VecDeque;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::budget::Reservation;

/// In stream mode the thread waits when the buffer holds more bytes than
/// this (ADR 0058 section 5: 1 MiB).
pub(crate) const STREAM_HIGH: usize = 1 << 20;

/// A thread that waits for room goes on when the buffer is down to this
/// (half of [`STREAM_HIGH`]).
pub(crate) const STREAM_LOW: usize = STREAM_HIGH / 2;

/// The wake-up of the loop of one script runtime (a page's runtimes share
/// one, each worker has its own): the bodies of the runtime signal it when
/// they have news. Several threads can signal at once; the function runs
/// once until the runtime takes the flag.
pub struct BodyWake {
    pending: AtomicBool,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// The collections that threads asked for and that the runtime
    /// answered (by number), and the condition variable of the answers.
    collections: Mutex<(u64, u64)>,
    answered: Condvar,
    /// The time of the last collection for the threads.
    last: Mutex<Option<Instant>>,
}

/// How long a thread waits for the runtime's answer to its request for a
/// collection ([`BodyWake::ask_collection`]). The runtime may be in a long
/// task or gone; the thread then goes on as if the collection freed nothing.
pub(crate) const COLLECTION_WAIT: Duration = Duration::from_secs(2);

impl BodyWake {
    /// A wake-up that calls `wake` (from any thread; it must not block).
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Arc<BodyWake> {
        Arc::new(BodyWake {
            pending: AtomicBool::new(false),
            wake,
            collections: Mutex::new((0, 0)),
            answered: Condvar::new(),
            last: Mutex::new(None),
        })
    }

    fn collections(&self) -> MutexGuard<'_, (u64, u64)> {
        self.collections
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// A thread whose part does not fit in the budget asks the runtime for a
    /// collection (unreachable responses hold their parts in the budget,
    /// outside the heap) and waits for the answer, at most
    /// [`COLLECTION_WAIT`]. The caller holds no lock.
    pub(crate) fn ask_collection(&self) {
        let ticket = {
            let mut collections = self.collections();
            collections.0 += 1;
            collections.0
        };
        self.pending.store(true, Ordering::Release);
        (self.wake)();
        let collections = self.collections();
        drop(
            self.answered
                .wait_timeout_while(collections, COLLECTION_WAIT, |c| c.1 < ticket)
                .unwrap_or_else(PoisonError::into_inner),
        );
    }

    /// Serves the threads that wait for a collection, if there are any: calls `collect` (at
    /// most once per second; a request that comes sooner after the last collection is answered
    /// without one, and the part fails), then answers them. The runtime calls it when it
    /// handles a wake-up.
    pub fn serve_collection(&self, collect: impl FnOnce()) {
        if !self.wants_collection() {
            return;
        }
        if self.collection_due() {
            collect();
        }
        self.answer_collection();
    }

    /// True if a thread waits for a collection.
    fn wants_collection(&self) -> bool {
        let collections = self.collections();
        collections.1 < collections.0
    }

    /// True at most once per second (wall time): a request for a collection
    /// that comes sooner after the last one is answered without one, and the
    /// part fails.
    fn collection_due(&self) -> bool {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        if last.is_some_and(|at| now.duration_since(at) < Duration::from_secs(1)) {
            return false;
        }
        *last = Some(now);
        true
    }

    /// Answers every thread that waits for a collection.
    fn answer_collection(&self) {
        {
            let mut collections = self.collections();
            collections.1 = collections.0;
        }
        self.answered.notify_all();
    }

    /// True if a body signalled since the last call: the runtime then asks
    /// its bodies for their news.
    pub fn take(&self) -> bool {
        self.pending.swap(false, Ordering::AcqRel)
    }

    /// True if a body signalled and the runtime did not look yet.
    pub fn is_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }

    /// Something changed for the runtime: a body or a socket has news.
    pub(crate) fn signal(&self) {
        if !self.pending.swap(true, Ordering::AcqRel) {
            (self.wake)();
        }
    }
}

impl fmt::Debug for BodyWake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BodyWake")
            .field("pending", &self.pending)
            .finish_non_exhaustive()
    }
}

/// How the body of an [`Incoming`] ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BodyEnd {
    /// All bytes arrived.
    Complete,
    /// The connection broke, the body was cut, or it did not fit in the
    /// budget: the description, for the log.
    Failed(String),
}

/// What a body that arrived whole was, for Resource Timing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BodyOutcome {
    /// The bytes as sent and after the content codings; `None` if the
    /// response did not allow the page to know them.
    pub sizes: Option<(u64, u64)>,
    /// From the request until the body was there.
    pub end: Duration,
}

/// What [`Incoming::push`] tells the thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pushed {
    /// Read the next part.
    Go,
    /// The buffer is full in stream mode: find a place to wait and call
    /// [`Incoming::wait_for_room`], or [`Incoming::pin_collect`].
    Full,
    /// Stop: the body was cancelled or failed.
    Stop,
}

/// What a reader got from [`Incoming::take`].
#[derive(Debug, Default)]
pub struct Taken {
    /// The bytes after the reader's position (at most what it asked for).
    pub bytes: Vec<u8>,
    /// Set when the reader is at the end of a body that ended.
    pub end: Option<BodyEnd>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Collect,
    Stream,
    /// Collect mode for good.
    Pinned,
}

struct Inner {
    /// The parts that some reader still needs; `first` is the position of
    /// the first byte of the first one.
    parts: VecDeque<Vec<u8>>,
    first: u64,
    /// The bytes that arrived.
    received: u64,
    /// The bytes that the readers may see (all of them except in virtual
    /// time, where the runtime reveals the staged body).
    revealed: u64,
    /// The position of each reader; a free slot is `None`.
    cursors: Vec<Option<u64>>,
    /// True once a reader was there: the body is cancelled when the last
    /// one goes.
    had_reader: bool,
    end: Option<BodyEnd>,
    cancelled: bool,
    mode: Mode,
    /// The thread waits for room.
    waiting: bool,
    news: bool,
    reservation: Option<Arc<Reservation>>,
    /// The sizes (as sent and decoded, if the page may know them) and the
    /// time from the request to the end of a body that arrived whole.
    outcome: Option<BodyOutcome>,
    /// What the thread asks to run when the body is cancelled (it may be in
    /// a blocking read: the loader puts another thread in its place).
    on_cancel: Option<Box<dyn FnOnce() + Send>>,
    /// What the thread asks to run when the body goes to stream mode: false
    /// if the thread cannot wait for the page (the body is then pinned to
    /// collect mode).
    on_stream: Option<StreamHook>,
}

/// The hook of [`Incoming::begin`] that runs when the body goes to stream
/// mode.
pub(crate) type StreamHook = Box<dyn FnOnce() -> bool + Send>;

impl Inner {
    fn buffered(&self) -> usize {
        usize::try_from(self.received - self.first).unwrap_or(usize::MAX)
    }

    /// Drops the parts that every reader has passed, and the bytes that
    /// they held leave the budget.
    fn trim(&mut self) {
        let lowest = self.cursors.iter().flatten().copied().min();
        let lowest = lowest.unwrap_or(self.received);
        while let Some(part) = self.parts.front() {
            let end = self.first + part.len() as u64;
            if end > lowest {
                break;
            }
            self.first = end;
            self.parts.pop_front();
        }
        self.account();
    }

    /// The budget holds what the buffer holds.
    fn account(&self) -> bool {
        match &self.reservation {
            Some(reservation) => reservation.set_response(self.buffered()),
            None => true,
        }
    }

    /// Up to `max` bytes from `position` on, within what is revealed.
    fn copy_from(&self, position: u64, max: usize) -> Vec<u8> {
        let available = usize::try_from(self.revealed.saturating_sub(position)).unwrap_or(max);
        let wanted = available.min(max);
        let mut bytes = Vec::with_capacity(wanted);
        let mut at = self.first;
        for part in &self.parts {
            if bytes.len() >= wanted {
                break;
            }
            let end = at + part.len() as u64;
            if end > position {
                let skip = usize::try_from(position.saturating_sub(at)).unwrap_or(0);
                let rest = part.get(skip..).unwrap_or_default();
                let room = wanted - bytes.len();
                bytes.extend_from_slice(rest.get(..room.min(rest.len())).unwrap_or_default());
            }
            at = end;
        }
        bytes
    }

    fn readers(&self) -> usize {
        self.cursors.iter().flatten().count()
    }

    /// The last part does not fit in the budget, also after a collection:
    /// the body fails, and its bytes go (every reader is at the end, which
    /// is the failure).
    fn fail_over_budget(&mut self) {
        let limit = self.reservation.as_ref().map_or(0, |r| r.limit());
        log::warn!(
            "a fetch() body does not fit in the memory budget of {limit} bytes for API requests"
        );
        self.end = Some(BodyEnd::Failed(format!(
            "the body does not fit in the budget of {limit} bytes"
        )));
        self.parts.clear();
        self.first = self.received;
        let end = self.received;
        for cursor in self.cursors.iter_mut().flatten() {
            *cursor = end;
        }
        self.account();
    }
}

/// The body of one response that arrives in parts: see the module comment.
pub struct Incoming {
    inner: Mutex<Inner>,
    /// The thread waits on it for room; a cancel and a change of mode wake it.
    room: Condvar,
    wake: Option<Arc<BodyWake>>,
}

/// Two bodies are equal only if they are the same object (a
/// [`Request`](crate::Request) is compared by value otherwise).
impl PartialEq for Incoming {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Eq for Incoming {}

impl fmt::Debug for Incoming {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let inner = self.lock();
        f.debug_struct("Incoming")
            .field("received", &inner.received)
            .field("buffered", &inner.buffered())
            .field("end", &inner.end)
            .field("cancelled", &inner.cancelled)
            .field("mode", &inner.mode)
            .finish_non_exhaustive()
    }
}

impl Incoming {
    /// A new body, open and empty. `wake` is the wake-up of the runtime
    /// that reads it (`None` for a body that the runtime fills itself, in
    /// virtual time).
    pub fn new(wake: Option<Arc<BodyWake>>) -> Arc<Incoming> {
        Arc::new(Incoming {
            inner: Mutex::new(Inner {
                parts: VecDeque::new(),
                first: 0,
                received: 0,
                revealed: 0,
                cursors: Vec::new(),
                had_reader: false,
                end: None,
                cancelled: false,
                mode: Mode::Collect,
                waiting: false,
                news: false,
                reservation: None,
                outcome: None,
                on_cancel: None,
                on_stream: None,
            }),
            room: Condvar::new(),
            wake,
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sets the news flag; the caller signals the wake-up if this returns
    /// true (after it released the lock).
    fn note(inner: &mut Inner) -> bool {
        !std::mem::replace(&mut inner.news, true)
    }

    fn signal(&self, signal: bool) {
        if signal && let Some(wake) = &self.wake {
            wake.signal();
        }
    }

    // ----- The thread that reads the body -----

    /// The thread starts to read the body: the parts count in
    /// `reservation`; `on_cancel` runs if the body is cancelled while it
    /// reads, and `on_stream` when the body goes to stream mode (each on the
    /// thread that changes the body, without a lock). False if it was
    /// cancelled before.
    pub(crate) fn begin(
        &self,
        reservation: Option<Arc<Reservation>>,
        on_cancel: Box<dyn FnOnce() + Send>,
        on_stream: StreamHook,
    ) -> bool {
        let mut inner = self.lock();
        if inner.cancelled {
            return false;
        }
        inner.reservation = reservation;
        inner.on_cancel = Some(on_cancel);
        inner.on_stream = Some(on_stream);
        true
    }

    /// Notes the sizes and the time of a body that arrived whole; the thread
    /// calls it before [`Incoming::finish`].
    pub(crate) fn set_outcome(&self, sizes: Option<(u64, u64)>, end: Duration) {
        self.lock().outcome = Some(BodyOutcome { sizes, end });
    }

    /// The sizes and the time of a body that arrived whole.
    pub fn outcome(&self) -> Option<BodyOutcome> {
        self.lock().outcome
    }

    /// The thread's part of the body ends (the hooks are no longer needed).
    pub(crate) fn release_thread(&self) {
        let hooks = {
            let mut inner = self.lock();
            (inner.on_cancel.take(), inner.on_stream.take())
        };
        drop(hooks);
    }

    /// A part arrived. See [`Pushed`]. A part that does not fit in the
    /// budget asks the runtime for a collection (real time) and fails the
    /// body if it still does not fit.
    pub(crate) fn push(&self, part: Vec<u8>) -> Pushed {
        let fits = {
            let mut inner = self.lock();
            if inner.cancelled || inner.end.is_some() {
                return Pushed::Stop;
            }
            if part.is_empty() {
                return Pushed::Go;
            }
            inner.received += part.len() as u64;
            inner.revealed = inner.received;
            inner.parts.push_back(part);
            inner.account()
        };
        if !fits && let Some(wake) = &self.wake {
            wake.ask_collection();
        }
        let (pushed, signal) = {
            let mut inner = self.lock();
            if inner.cancelled {
                return Pushed::Stop;
            }
            if !inner.account() {
                inner.fail_over_budget();
                (Pushed::Stop, Self::note(&mut inner))
            } else if inner.mode == Mode::Stream && inner.buffered() > STREAM_HIGH {
                (Pushed::Full, Self::note(&mut inner))
            } else {
                (Pushed::Go, Self::note(&mut inner))
            }
        };
        self.signal(signal);
        pushed
    }

    /// Waits until the buffer is down to [`STREAM_LOW`], the body is
    /// cancelled or it went back to collect mode. False if it was
    /// cancelled.
    pub(crate) fn wait_for_room(&self) -> bool {
        let mut inner = self.lock();
        while !inner.cancelled && inner.mode == Mode::Stream && inner.buffered() > STREAM_LOW {
            inner.waiting = true;
            inner = self
                .room
                .wait(inner)
                .unwrap_or_else(PoisonError::into_inner);
        }
        inner.waiting = false;
        !inner.cancelled
    }

    /// The body stays in collect mode: its thread never waits.
    pub fn pin_collect(&self) {
        let mut inner = self.lock();
        inner.mode = Mode::Pinned;
        inner.waiting = false;
        self.room.notify_all();
    }

    /// The body ended (or failed). Nothing if it ended before or was
    /// cancelled.
    pub(crate) fn finish(&self, end: BodyEnd) {
        let signal = {
            let mut inner = self.lock();
            if inner.cancelled || inner.end.is_some() {
                return;
            }
            inner.end = Some(end);
            Self::note(&mut inner)
        };
        self.signal(signal);
    }

    /// True if the body was cancelled.
    pub fn is_cancelled(&self) -> bool {
        self.lock().cancelled
    }

    // ----- The runtime -----

    /// Virtual time: the whole body arrived (`bytes`); the readers see it
    /// as [`Incoming::reveal`] shows it. The bytes count in `reservation`.
    pub fn stage(&self, bytes: Vec<u8>, reservation: Option<Arc<Reservation>>) {
        let mut inner = self.lock();
        if inner.cancelled {
            return;
        }
        inner.reservation = reservation;
        inner.received = bytes.len() as u64;
        if !bytes.is_empty() {
            inner.parts.push_back(bytes);
        }
        inner.account();
    }

    /// Virtual time: shows `bytes` more of the staged body; the end is
    /// there when all is shown. True when all is shown.
    pub fn reveal(&self, bytes: usize) -> bool {
        let mut inner = self.lock();
        inner.revealed = inner
            .revealed
            .saturating_add(bytes as u64)
            .min(inner.received);
        if inner.revealed == inner.received && inner.end.is_none() && !inner.cancelled {
            inner.end = Some(BodyEnd::Complete);
        }
        inner.revealed == inner.received
    }

    /// A new reader at the start of the body: its cursor.
    pub fn open_cursor(&self) -> usize {
        let mut inner = self.lock();
        inner.had_reader = true;
        let position = inner.first;
        Self::add_cursor(&mut inner, position)
    }

    fn add_cursor(inner: &mut Inner, position: u64) -> usize {
        if let Some(index) = inner.cursors.iter().position(Option::is_none)
            && let Some(slot) = inner.cursors.get_mut(index)
        {
            *slot = Some(position);
            return index;
        }
        inner.cursors.push(Some(position));
        inner.cursors.len() - 1
    }

    /// A second reader at the position of `cursor` (a clone): the body
    /// stays in collect mode for good.
    pub fn fork_cursor(&self, cursor: usize) -> usize {
        let index = {
            let mut inner = self.lock();
            inner.mode = Mode::Pinned;
            inner.waiting = false;
            let position = inner.cursors.get(cursor).copied().flatten();
            let position = position.unwrap_or(inner.received);
            Self::add_cursor(&mut inner, position)
        };
        self.room.notify_all();
        index
    }

    /// The reader of `cursor` goes. When it was the last one, the body is
    /// cancelled.
    pub fn close_cursor(&self, cursor: usize) {
        let last = {
            let mut inner = self.lock();
            if let Some(slot) = inner.cursors.get_mut(cursor) {
                *slot = None;
            }
            while inner.cursors.last().is_some_and(Option::is_none) {
                inner.cursors.pop();
            }
            if inner.readers() > 0 {
                inner.trim();
                self.room.notify_all();
                return;
            }
            inner.had_reader
        };
        if last {
            self.cancel();
        }
    }

    /// Up to `max` bytes after the position of `cursor`, which moves past
    /// them; and the end, if the cursor is at the end of a body that ended.
    pub fn take(&self, cursor: usize, max: usize) -> Taken {
        let mut inner = self.lock();
        let Some(position) = inner.cursors.get(cursor).copied().flatten() else {
            return Taken::default();
        };
        let bytes = inner.copy_from(position, max);
        let position = position + bytes.len() as u64;
        if let Some(slot) = inner.cursors.get_mut(cursor) {
            *slot = Some(position);
        }
        let end = (position >= inner.revealed)
            .then(|| inner.end.clone())
            .flatten();
        if !bytes.is_empty() {
            let before = inner.buffered();
            inner.trim();
            if before > STREAM_LOW && inner.buffered() <= STREAM_LOW {
                // The thread goes on: it no longer waits, also before it runs
                // (the page's loops count the body as arriving again).
                inner.waiting = false;
                self.room.notify_all();
            }
        }
        Taken { bytes, end }
    }

    /// How the body ended, once all of it is there for the readers.
    pub fn end(&self) -> Option<BodyEnd> {
        let inner = self.lock();
        if inner.revealed < inner.received {
            return None;
        }
        inner.end.clone()
    }

    /// The bytes after the position of `cursor` that a reader can take now.
    pub fn available(&self, cursor: usize) -> u64 {
        let inner = self.lock();
        let position = inner.cursors.get(cursor).copied().flatten();
        position.map_or(0, |position| inner.revealed.saturating_sub(position))
    }

    /// The first read of `body`: the body goes to stream mode, unless it is
    /// pinned to collect mode. The thread's stream hook runs (the loader
    /// moves the thread out of its pool, M22 step 6 review); if it fails,
    /// the body is pinned to collect mode. True if the body is in stream mode.
    pub fn want_stream(&self) -> bool {
        let hook = {
            let mut inner = self.lock();
            if inner.mode != Mode::Collect {
                return inner.mode == Mode::Stream;
            }
            inner.mode = Mode::Stream;
            inner.on_stream.take()
        };
        // Without the lock: the hook takes the loader's lock and may start a
        // thread.
        if let Some(hook) = hook
            && !hook()
        {
            self.pin_collect();
            return false;
        }
        true
    }

    /// True if the thread waits for room (stream mode with a full buffer).
    pub fn thread_waits(&self) -> bool {
        self.lock().waiting
    }

    /// True while the body arrives and the thread does not wait for the
    /// page, or a change waits for the runtime's look (the page's loops count
    /// it as work in progress).
    pub fn is_arriving(&self) -> bool {
        let inner = self.lock();
        inner.news || (!inner.cancelled && inner.end.is_none() && !inner.waiting)
    }

    /// True if the body ended, failed or was cancelled.
    pub fn is_done(&self) -> bool {
        let inner = self.lock();
        inner.cancelled || inner.end.is_some()
    }

    /// True once if something changed since the last call.
    pub fn take_news(&self) -> bool {
        std::mem::replace(&mut self.lock().news, false)
    }

    /// Nobody reads the body any more, or the fetch was aborted: the parts
    /// go, the thread stops at its next part, and the cancel hook runs.
    pub fn cancel(&self) {
        let (hook, parts, signal) = {
            let mut inner = self.lock();
            if inner.cancelled {
                return;
            }
            inner.cancelled = true;
            inner.waiting = false;
            let parts = std::mem::take(&mut inner.parts);
            inner.first = inner.received;
            inner.account();
            // The runtime drops the body from its table at its next look.
            (inner.on_cancel.take(), parts, Self::note(&mut inner))
        };
        self.room.notify_all();
        self.signal(signal);
        // The drop of the parts and the hook run without the lock.
        drop(parts);
        if let Some(hook) = hook {
            hook();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;
    use crate::budget::ByteBudget;

    fn counting_wake() -> (Arc<BodyWake>, Arc<AtomicUsize>) {
        let count = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&count);
        let wake = BodyWake::new(Arc::new(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        }));
        (wake, count)
    }

    #[test]
    fn readers_have_their_own_positions_and_parts_go_when_all_passed() {
        let budget = ByteBudget::new(1000);
        let incoming = Incoming::new(None);
        assert!(incoming.begin(
            Reservation::new(&budget, 0),
            Box::new(|| {}),
            Box::new(|| true)
        ));
        let a = incoming.open_cursor();
        assert_eq!(incoming.push(b"hello".to_vec()), Pushed::Go);
        let b = incoming.fork_cursor(a);
        assert_eq!(incoming.take(a, 3).bytes, b"hel");
        assert_eq!(incoming.push(b" world".to_vec()), Pushed::Go);
        assert_eq!(budget.used(), 11);
        assert_eq!(incoming.take(a, 100).bytes, b"lo world");
        assert_eq!(budget.used(), 11, "b still needs them");
        assert_eq!(incoming.take(b, 100).bytes, b"hello world");
        assert_eq!(budget.used(), 0);
        incoming.finish(BodyEnd::Complete);
        assert_eq!(incoming.take(a, 100).end, Some(BodyEnd::Complete));
        incoming.close_cursor(a);
        assert!(!incoming.is_cancelled());
        incoming.close_cursor(b);
        assert!(incoming.is_cancelled(), "the last reader went");
    }

    #[test]
    fn a_part_past_the_budget_fails_the_body_and_frees_its_bytes() {
        let budget = ByteBudget::new(10);
        let incoming = Incoming::new(None);
        incoming.begin(
            Reservation::new(&budget, 0),
            Box::new(|| {}),
            Box::new(|| true),
        );
        let a = incoming.open_cursor();
        assert_eq!(incoming.push(vec![1; 8]), Pushed::Go);
        assert_eq!(incoming.push(vec![1; 8]), Pushed::Stop);
        assert_eq!(budget.used(), 0);
        let taken = incoming.take(a, 100);
        assert_eq!(taken.bytes.len(), 0);
        assert!(matches!(taken.end, Some(BodyEnd::Failed(_))));
    }

    #[test]
    fn one_wake_up_until_the_runtime_looks() {
        let (wake, count) = counting_wake();
        let incoming = Incoming::new(Some(Arc::clone(&wake)));
        let other = Incoming::new(Some(Arc::clone(&wake)));
        for _ in 0..10 {
            incoming.push(vec![1]);
            other.push(vec![2]);
        }
        assert_eq!(count.load(Ordering::Relaxed), 1);
        assert!(wake.take());
        assert!(incoming.take_news() && other.take_news());
        assert!(!incoming.take_news());
        other.finish(BodyEnd::Complete);
        assert_eq!(count.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn the_thread_waits_in_stream_mode_until_half_was_taken() {
        let incoming = Incoming::new(None);
        let cursor = incoming.open_cursor();
        incoming.want_stream();
        let part = vec![0; 256 << 10];
        let mut pushed = 0;
        while incoming.push(part.clone()) == Pushed::Go {
            pushed += 1;
        }
        assert_eq!(pushed, 4, "full above 1 MiB");
        let thread = {
            let incoming = Arc::clone(&incoming);
            std::thread::spawn(move || incoming.wait_for_room())
        };
        while !incoming.thread_waits() {
            std::thread::yield_now();
        }
        assert!(incoming.is_arriving(), "until the runtime looks");
        assert!(incoming.take_news());
        assert!(!incoming.is_arriving());
        // Not enough: 1.25 MiB - 512 KiB stays above the low mark.
        assert_eq!(incoming.take(cursor, 512 << 10).bytes.len(), 512 << 10);
        assert!(incoming.thread_waits());
        incoming.take(cursor, 512 << 10);
        // At once, before the thread runs: the page must not take the body for idle.
        assert!(!incoming.thread_waits());
        assert!(incoming.is_arriving());
        assert!(thread.join().unwrap());
    }

    #[test]
    fn a_cancel_wakes_the_thread_and_runs_the_hook_once() {
        let incoming = Incoming::new(None);
        let hooks = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&hooks);
        incoming.begin(
            None,
            Box::new(move || {
                counter.fetch_add(1, Ordering::Relaxed);
            }),
            Box::new(|| true),
        );
        let cursor = incoming.open_cursor();
        incoming.want_stream();
        while incoming.push(vec![0; 1 << 20]) == Pushed::Go {}
        let thread = {
            let incoming = Arc::clone(&incoming);
            std::thread::spawn(move || incoming.wait_for_room())
        };
        while !incoming.thread_waits() {
            std::thread::yield_now();
        }
        incoming.close_cursor(cursor);
        assert!(!thread.join().unwrap());
        incoming.cancel();
        assert_eq!(hooks.load(Ordering::Relaxed), 1);
        assert_eq!(incoming.push(vec![1]), Pushed::Stop);
    }

    /// M22 step 6 review (S1): the first read of `body` runs the thread's
    /// stream hook once, without the lock; a refusal pins the body to collect
    /// mode, so its thread never waits.
    #[test]
    fn stream_mode_runs_the_stream_hook_and_a_refusal_pins_the_body() {
        let incoming = Incoming::new(None);
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let inside = Arc::clone(&incoming);
        incoming.begin(
            None,
            Box::new(|| {}),
            Box::new(move || {
                counter.fetch_add(1, Ordering::Relaxed);
                // The lock is free: the hook may look at the body.
                !inside.is_done()
            }),
        );
        incoming.open_cursor();
        incoming.want_stream();
        incoming.want_stream();
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        incoming.release_thread();
        let refused = Incoming::new(None);
        refused.begin(None, Box::new(|| {}), Box::new(|| false));
        refused.open_cursor();
        refused.want_stream();
        for _ in 0..8 {
            assert_eq!(refused.push(vec![0; 256 << 10]), Pushed::Go);
        }
    }

    #[test]
    fn a_staged_body_shows_its_parts_one_by_one() {
        let incoming = Incoming::new(None);
        let cursor = incoming.open_cursor();
        incoming.stage(vec![7; 10], None);
        assert_eq!(incoming.take(cursor, 100).bytes.len(), 0);
        assert!(!incoming.reveal(4));
        let taken = incoming.take(cursor, 100);
        assert_eq!((taken.bytes.len(), taken.end), (4, None));
        assert!(incoming.reveal(100));
        let taken = incoming.take(cursor, 100);
        assert_eq!((taken.bytes.len(), taken.end), (6, Some(BodyEnd::Complete)));
    }
}
