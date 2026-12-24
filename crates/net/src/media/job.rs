//! The fetch job of a media resource: it runs on a thread of the pool,
//! opens `Range` requests, reads their bodies in chunks into the block
//! cache, and ends when the cache holds enough, the resource is cancelled
//! or the reader needs another place (ADR 0047 section 5).
//!
//! Each network read adds its bytes to the partial block of the cache and
//! wakes the readers (`Job::fill`). A job that is replaced or cancelled
//! never touches the cache again: the change of the epoch dropped its
//! partial block. A lost connection of a stream ends the job (the bytes
//! that arrived stay readable; the reader waits until the cancel).
//!
//! A resource has at most one current job (its *epoch*). When the reader
//! seeks away, the resource starts a job with the next epoch; the old job,
//! which may wait for the network, ends at its next check without touching
//! the state.

use std::io::{self, Read};
use std::sync::Arc;
use std::time::{Duration, Instant};

use log::{debug, warn};
use url::Url;

use super::cache::{BLOCK, BLOCK_U64};
use super::pool::Slot;
use super::{FAR_BLOCKS, FirstResponse, Inner, MAX_DISCARDED_BYTES, State, Status};
use crate::cors_fetch::fetch_request_with;
use crate::error::NetError;
use crate::range::{ContentRange, parse_content_range};
use crate::response::Response;

/// How often a read of a block fails without completing a block before the
/// resource fails (a server that closes the connection again and again).
const MAX_FAILURES: u32 = 3;

/// The most bytes of one network read (a read returns what has arrived, up
/// to this size).
const CHUNK: usize = 32 * 1024;

/// How long a job that waits for room or for the reader sleeps at most
/// before it looks again (the page budget changes without a signal).
const WAIT: Duration = Duration::from_millis(100);

/// How often a running job writes the size of its cache to the log (a
/// `debug!` line, for the memory measurements of `docs/testing.md`).
const CACHE_REPORT: Duration = Duration::from_secs(60);

/// The work of one epoch of a resource.
pub(crate) struct Job {
    inner: Arc<Inner>,
    epoch: u64,
    /// Opens the resource (the request for the first bytes decides whether
    /// it can seek).
    first: bool,
    /// False until the pool runs it: a job that is dropped before fails the
    /// resource (the pool has no thread).
    ran: bool,
}

/// An open response being read.
struct Conn {
    body: Box<dyn Read + Send>,
    /// The next block that the body gives.
    next: u64,
    /// The body is a whole one from byte 0 of a seekable resource (a server
    /// that ignores `Range`): the blocks before the one that the reader
    /// needs are discarded, and the job reads on to reach it.
    sequential: bool,
}

/// An answer to a range request that passed the checks.
struct Opened {
    body: Box<dyn Read + Send>,
    /// The `Content-Range` of a 206.
    range: Option<ContentRange>,
    /// The `Content-Length` of a 200 with `Accept-Ranges: bytes`: the
    /// server claims ranges and ignores them.
    claimed: Option<u64>,
    url: Url,
}

/// How reading a block ended.
enum Filled {
    /// `BLOCK` bytes.
    Full,
    /// The body ended after this many bytes (fewer than `BLOCK`).
    End,
    /// The read failed after this many bytes.
    Failed(io::Error),
}

impl Job {
    pub(crate) fn new(inner: Arc<Inner>, epoch: u64, first: bool) -> Job {
        Job {
            inner,
            epoch,
            first,
            ran: false,
        }
    }

    /// Runs the job on a pool thread.
    pub(crate) fn run(mut self, slot: &Arc<Slot>) {
        self.ran = true;
        {
            let mut st = self.inner.lock();
            if !self.current(&st) {
                return;
            }
            if let Some(job) = st.job.as_mut() {
                job.slot = Some(Arc::clone(slot));
            }
        }
        let result = self.work();
        self.finish(result);
    }

    /// True while this job is the job of the resource.
    fn current(&self, st: &State) -> bool {
        !st.cancelled && st.epoch == self.epoch
    }

    fn finish(&self, result: Result<(), NetError>) {
        if let Err(error) = result {
            let mut st = self.inner.lock();
            if self.current(&st) {
                warn!("media {}: {error}", st.final_url);
                st.job = None;
                st.status = Status::Failed(Arc::new(error));
            }
        }
        self.inner.signal();
    }

    fn work(&self) -> Result<(), NetError> {
        let inner = &*self.inner;
        let mut conn: Option<Conn> = None;
        let mut buf = vec![0u8; CHUNK];
        let mut failures = 0;
        // The connection was lost and the next one continues the same seek:
        // the bytes that it discards count with those of the lost one.
        let mut retried = false;
        let mut last_report = Instant::now();
        if self.first {
            let opened = self.open(0, true)?;
            let mut st = inner.lock();
            if !self.current(&st) {
                return Ok(());
            }
            st.apply_first(&opened.url, first_response(&opened));
            inner.signal();
            let sequential = st.ignores_range;
            conn = Some(Conn {
                body: opened.body,
                next: 0,
                sequential,
            });
            if let Some(job) = st.job.as_mut() {
                job.sequential = sequential;
            }
        }
        loop {
            // Also while a stream waits (the `continue` below).
            if last_report.elapsed() >= CACHE_REPORT {
                last_report = Instant::now();
                report_cache(inner);
            }
            let (want, seekable) = {
                let mut st = inner.lock();
                if !self.current(&st) {
                    return Ok(());
                }
                match st.desired(true) {
                    Some(block) => (block, st.seekable),
                    // The cache holds enough, or everything.
                    None if st.seekable || st.end.is_some() => {
                        st.job = None;
                        inner.signal();
                        return Ok(());
                    }
                    // A stream cannot reopen: the connection waits.
                    None => {
                        let _ = inner.job_cv.wait_timeout(st, WAIT);
                        continue;
                    }
                }
            };
            // A stream reads on from where it is; a seekable resource
            // reopens when the wanted block is behind the body or more than
            // `FAR_BLOCKS` ahead of it. `Inner::plan` (mod.rs) makes the same
            // check from the reader's side; either alone is enough for a
            // right result, both exist because the position changes between
            // the two checks.
            let fits = conn.as_ref().is_some_and(|c| {
                !seekable || (c.next <= want && (c.sequential || want - c.next <= FAR_BLOCKS))
            });
            if !fits {
                if failures >= MAX_FAILURES {
                    return Err(NetError::Range(
                        "the connection failed again and again".into(),
                    ));
                }
                // Close the old connection before the new one opens.
                drop(conn.take());
                let opened = self.open(want, false)?;
                let mut st = inner.lock();
                if !self.current(&st) {
                    return Ok(());
                }
                // A 206 starts at the wanted block; a 200 (a server that
                // ignores `Range`) at byte 0.
                let sequential = opened.range.is_none();
                let next = if sequential { 0 } else { want };
                // The bound of discarded bytes is per seek: a new seek
                // starts the count, the reopening after a failure does not
                // (else a server that cuts its bodies short would be read
                // again and again without a bound).
                if !retried {
                    st.discarded = 0;
                }
                retried = false;
                if let Some(job) = st.job.as_mut() {
                    job.cur = next;
                    job.sequential = sequential;
                }
                conn = Some(Conn {
                    body: opened.body,
                    next,
                    sequential,
                });
            }
            let Some(open) = conn.as_mut() else {
                continue;
            };
            match self.read_block(open, want, &mut buf)? {
                Step::Block => failures = 0,
                Step::Retry => {
                    failures += 1;
                    retried = true;
                    conn = None;
                }
                Step::Wait => {}
                // `read_block` ended the job (`State::job` is `None`): the
                // thread and the place of the pool are free.
                Step::Lost | Step::Gone => return Ok(()),
            }
        }
    }

    /// Reads the block `conn.next` into the cache (or skips it when it is
    /// there already, or, for a body from byte 0, when it is before the
    /// block `want` that the reader needs). `buf` is the read buffer of the
    /// job.
    fn read_block(&self, conn: &mut Conn, want: u64, buf: &mut [u8]) -> Result<Step, NetError> {
        let inner = &*self.inner;
        let index = conn.next;
        let skip = {
            let mut st = inner.lock();
            if !self.current(&st) {
                return Ok(Step::Gone);
            }
            let skip = st.cache.contains(index) || (conn.sequential && index < want);
            if skip && conn.sequential && st.discarded >= MAX_DISCARDED_BYTES {
                return Err(NetError::Range(format!(
                    "the server ignores Range: {} bytes were read and discarded to reach the wanted block",
                    st.discarded
                )));
            }
            if !skip {
                let read_block = st.pos / BLOCK_U64;
                let room = st.cache.reserve(read_block, BLOCK);
                st.stalled = !room;
                if !room {
                    // No room: wait for the reader to consume, or for the
                    // other resources of the page to free memory.
                    let _ = inner.job_cv.wait_timeout(st, WAIT);
                    return Ok(Step::Wait);
                }
                st.cache.begin_partial(index);
            }
            skip
        };
        let Some((filled, read)) = self.fill(conn.body.as_mut(), skip, buf, index) else {
            return Ok(Step::Gone);
        };
        let mut st = inner.lock();
        if skip && conn.sequential {
            st.discarded = st.discarded.saturating_add(read as u64);
        }
        // A job that is not current has no partial block any more: the
        // change of the epoch dropped it (`State::next_epoch`).
        if !self.current(&st) {
            return Ok(Step::Gone);
        }
        let step = match filled {
            Filled::Full => Step::Block,
            Filled::End => {
                let total = index * BLOCK_U64 + read as u64;
                match st.size {
                    Some(size) if total < size => Step::Retry,
                    Some(_) => Step::Block,
                    None => {
                        st.end = Some(total);
                        Step::Block
                    }
                }
            }
            Filled::Failed(error) => {
                debug!(
                    "media {}: read failed at block {index}: {error}",
                    st.final_url
                );
                if st.seekable {
                    Step::Retry
                } else {
                    // A stream cannot reopen: a lost connection is a wait
                    // (Chromium: `waiting`, no `error`), not the end. The
                    // job ends and frees its thread and place; the reader
                    // waits on `reader_cv` until the cancel.
                    warn!("media {}: the connection was lost: {error}", st.final_url);
                    st.connection_lost = true;
                    st.job = None;
                    Step::Lost
                }
            }
        };
        if !skip {
            match step {
                Step::Block => st.cache.finish_partial(),
                // The bytes that arrived stay readable; the block never
                // completes.
                Step::Lost => {}
                _ => st.cache.drop_partial(),
            }
        }
        if matches!(step, Step::Block) {
            conn.next += 1;
            if let Some(job) = st.job.as_mut() {
                job.cur = conn.next;
            }
        }
        drop(st);
        inner.signal();
        Ok(step)
    }

    /// Sends `bytes=START-` for the block `block` and checks the answer.
    /// `first_open` is true for the request that opens the resource.
    fn open(&self, block: u64, first_open: bool) -> Result<Opened, NetError> {
        let inner = &*self.inner;
        let mut request = inner.template.clone();
        let (url, size, ignores) = {
            let mut st = inner.lock();
            st.requests += 1;
            (st.final_url.clone(), st.size, st.ignores_range)
        };
        request.url = url;
        request
            .headers
            .set("range", format!("bytes={}-", block * BLOCK_U64));
        debug!("media request {} bytes={}-", request.url, block * BLOCK_U64);
        let (fetched, body) =
            fetch_request_with(&*inner.fetcher, request, &inner.preflights, &|request| {
                let streamed = inner.fetcher.fetch_stream(request)?;
                Ok((streamed.head, streamed.body))
            })?;
        let head = fetched.response;
        // Before a byte of the body is read: the response may mix origins
        // (each request has its own redirects).
        inner
            .lock()
            .origins
            .admit(inner.template.initiator.as_ref(), fetched.kind, &head.url)?;
        let range = check_response(&head, block, size, first_open, ignores)?;
        let claimed = claimed_length(&head).filter(|_| range.is_none());
        if ignores && range.is_none() && claimed != size {
            return Err(NetError::Range(
                "the size changed in a response that ignores Range".into(),
            ));
        }
        Ok(Opened {
            body,
            range,
            claimed,
            url: head.url,
        })
    }
}

/// What to do after a block.
enum Step {
    /// The block is in the cache (or was skipped).
    Block,
    /// The body failed or ended early: open a new one.
    Retry,
    /// No room: look again.
    Wait,
    /// The connection of a stream was lost: the job has ended (no job is
    /// current; the bytes that arrived stay readable).
    Lost,
    /// The job is not current any more.
    Gone,
}

impl Job {
    /// Reads up to `BLOCK` bytes of the body. Each network read adds its
    /// bytes to the partial block of the cache and wakes the readers (or,
    /// when `skip`, discards them: no partial block exists). Returns how it
    /// ended and the bytes read, or `None` when the job is not current any
    /// more. `buf` is the job's read buffer.
    fn fill(
        &self,
        body: &mut dyn Read,
        skip: bool,
        buf: &mut [u8],
        index: u64,
    ) -> Option<(Filled, usize)> {
        let mut total = 0;
        while total < BLOCK {
            if !skip && !self.wait_for_window(index * BLOCK_U64 + total as u64) {
                return None;
            }
            let n = buf.len().min(BLOCK - total);
            let read_at = Instant::now();
            let result = body.read(&mut buf[..n]);
            let took = read_at.elapsed();
            match result {
                Ok(0) => return Some((Filled::End, total)),
                Ok(n) => {
                    total += n;
                    self.note_read(n, took);
                    // Counted for every network read, also of a job that a
                    // seek made stale and bytes that are discarded: the
                    // count tells that the network delivers (the engine's
                    // `stalled` and quiet checks), not that the bytes are
                    // used. A stale job ends at its next `append`.
                    self.inner.count_received(n);
                    if !skip && !self.append(&buf[..n]) {
                        return None;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Some((Filled::Failed(error), total)),
            }
        }
        Some((Filled::Full, total))
    }

    /// Adds a network read to the rate of the server (`State::reach`).
    fn note_read(&self, bytes: usize, took: Duration) {
        let mut st = self.inner.lock();
        st.body_bytes = st.body_bytes.saturating_add(bytes as u64);
        st.body_time = st.body_time.saturating_add(took);
    }

    /// The window of a live stream (M16 step 3a): while the cache holds
    /// [`State::stream_window`] bytes ahead of the reader, the job does not
    /// read the network (the rest stays in the socket, as in Chromium), and
    /// the resource counts as idle (`MediaStats::idle`: the owner's
    /// `suspend`). `at` is the byte position that the job has reached. Returns
    /// true when the job may read, false when it is not current any more. A
    /// resource that is no live stream never waits.
    fn wait_for_window(&self, at: u64) -> bool {
        let inner = &*self.inner;
        let mut st = inner.lock();
        loop {
            if !self.current(&st) {
                return false;
            }
            let full = st
                .stream_window()
                .is_some_and(|window| at.saturating_sub(st.pos) >= window);
            if st.window_full != full {
                st.window_full = full;
                // The owner hears of the edge: it is its `suspend`.
                drop(st);
                inner.signal();
                st = inner.lock();
                continue;
            }
            if !full {
                return true;
            }
            st = inner
                .job_cv
                .wait_timeout(st, WAIT)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
    }

    /// Adds bytes to the partial block and wakes the readers (not the
    /// owner: the owner hears of complete blocks). False when the job is not
    /// current.
    fn append(&self, bytes: &[u8]) -> bool {
        {
            let mut st = self.inner.lock();
            if !self.current(&st) {
                return false;
            }
            st.cache.append_partial(bytes);
        }
        // Every read that adds bytes wakes the readers: a reader waits on
        // this condition variable for the bytes at its position.
        self.inner.reader_cv.notify_all();
        true
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if self.ran {
            return;
        }
        let mut st = self.inner.lock();
        if self.current(&st) {
            st.job = None;
            st.status = Status::Failed(Arc::new(NetError::Internal(
                "no thread for the media fetch".into(),
            )));
        }
        drop(st);
        self.inner.signal();
    }
}

/// The `Content-Length` of a 200 that says `Accept-Ranges: bytes`: the
/// server claims that it serves ranges, and the body is the whole resource.
fn claimed_length(head: &Response) -> Option<u64> {
    if head.status != 200 {
        return None;
    }
    let accepts = head.headers.get("accept-ranges").is_some_and(|value| {
        value
            .split(',')
            .any(|unit| unit.trim().eq_ignore_ascii_case("bytes"))
    });
    if !accepts {
        return None;
    }
    head.headers
        .get("content-length")
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|&length| length > 0)
}

/// Checks the status and the `Content-Range` of the answer to the request
/// for `block`. `ignores` is true for a resource whose server answered the
/// first request with a 200 that claims ranges: it answers 200 to the later
/// ones too.
fn check_response(
    head: &Response,
    block: u64,
    size: Option<u64>,
    first: bool,
    ignores: bool,
) -> Result<Option<ContentRange>, NetError> {
    match head.status {
        206 => {
            let range = head
                .headers
                .get("content-range")
                .and_then(parse_content_range)
                .ok_or_else(|| NetError::Range("no valid Content-Range in a 206".into()))?;
            if range.start != block * BLOCK_U64 {
                return Err(NetError::Range(format!(
                    "asked for byte {}, got {}",
                    block * BLOCK_U64,
                    range.start
                )));
            }
            if let (Some(total), Some(known)) = (range.total, size)
                && total != known
            {
                return Err(NetError::Range(format!(
                    "the size changed from {known} to {total}"
                )));
            }
            Ok(Some(range))
        }
        // The whole body from byte 0: a server that ignores `Range`. For a
        // later request it is an answer only when it starts at byte 0.
        200 if first || block == 0 || ignores => Ok(None),
        200 => Err(NetError::Range(
            "the server answered 200 to a request for a later range".into(),
        )),
        status => Err(NetError::Status(status)),
    }
}

fn first_response(opened: &Opened) -> FirstResponse {
    match opened.range {
        Some(ContentRange {
            total: Some(size), ..
        }) => FirstResponse::Seekable {
            size,
            ignores_range: false,
        },
        // A 200 that claims ranges (see the module comment of `media`).
        None => opened
            .claimed
            .map_or(FirstResponse::Stream, |size| FirstResponse::Seekable {
                size,
                ignores_range: true,
            }),
        Some(_) => FirstResponse::Stream,
    }
}

/// Writes the size of the cache to the log (`CACHE_REPORT`). The values are
/// copied before the line is written, so a slow log never holds the lock
/// that the reader needs.
fn report_cache(inner: &Inner) {
    if !log::log_enabled!(log::Level::Debug) {
        return;
    }
    let (reserved, limit, peak, pos, url) = {
        let st = inner.lock();
        (
            st.cache.reserved(),
            st.cache.limit(),
            st.cache.peak(),
            st.pos,
            st.final_url.clone(),
        )
    };
    debug!("media cache {reserved} B (limit {limit} B, peak {peak} B, read at {pos}) {url}");
}
