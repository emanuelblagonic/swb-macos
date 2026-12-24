//! The media byte source (ADR 0047 section 5, M14 feature 4): a resource
//! that a demux thread reads with blocking calls, over HTTP(S) with `Range`
//! requests, a local file, or bytes in memory.
//!
//! [`Loader::open_media`](crate::Loader::open_media) returns a
//! [`MediaResource`]: `read`, `seek` and `size` block the calling thread;
//! [`MediaHandle::cancel`] (any thread) makes a blocked call return an
//! error at once. The owner (the element) keeps a [`MediaHandle`] to set the
//! read-ahead ([`ReadAhead`]) and to see the state ([`MediaStats`]).
//!
//! **HTTP(S).** The first request is `GET` with `Range: bytes=0-` and
//! `Accept-Encoding: identity`. A 206 with `Content-Range` gives the size
//! and makes the resource seekable; a 200 makes it a stream: [`size`] is
//! `None` and seeks fail, except back within the bytes that the cache still
//! holds. Exception (M14 feature 6a, measured in Chromium):
//! a 200 with `Accept-Ranges: bytes` and a `Content-Length` makes the
//! resource seekable too, with the length as its size. The server ignores
//! `Range`, so a later request gets the whole body from byte 0; the job
//! reads it and discards the bytes before the block that the reader needs
//! (Chromium does the same: it sends `bytes=N-` and reads the 200). The
//! bytes read and discarded so are bounded per seek
//! ([`MAX_DISCARDED_BYTES`], 256 MiB): a seek that needs more fails the
//! resource, so a server that claims a length that it does not have costs
//! a bounded amount of bandwidth. A seek that the body cannot reach in
//! `REACH_MAX_SECONDS` at the server's rate (a body at the pace of the
//! media) fails at once as a seek, not as the resource (`Inner::wait_reach`,
//! M16 step 3b2). Other statuses fail the resource with
//! [`NetError::Status`]. Redirects, CORS and cookies are those of the
//! request (`fetch_request_with`); the later requests go to the final URL.
//!
//! **Origins.** Each request can be redirected on its own, so each response
//! is checked before its body is read ([`origin`], HTML "verify a media
//! response"): a response of another origin than the earlier ones, which the
//! page may not read, fails the resource, and
//! [`MediaHandle::cors_same_origin`] says whether the page may read every
//! response that the resource got.
//!
//! **Cache.** A job on a thread of the media pool ([`pool`]) reads the
//! body in chunks into 64 KiB blocks ([`cache`]). A read that needs a block
//! that is not there and is more than 1 MiB ahead of the running request,
//! or behind it, cancels that request's job and opens `bytes=N-` at the
//! block boundary. When the cache holds the read-ahead target ahead of the
//! reader, the job ends and drops the response (as Chromium cancels it);
//! when the reader comes within half of the target a new job opens
//! `bytes=N-`. The memory of the blocks is within a limit per resource
//! (64 MiB, 8 MiB of it behind the read position) and the [`ByteBudget`] of
//! the page (512 MiB); a job that cannot reserve a block waits (`stalled`
//! in [`MediaStats`]).
//!
//! **Live streams (M16 step 3a).** A resource without a size, ranges and
//! duration is read only a *window* ahead of its reader
//! ([`STREAM_WINDOW_SECONDS`] of media by the rate that the owner tells with
//! [`MediaHandle::set_stream_rate`], at least 32 KiB): the job waits in its
//! read loop (`Job::wait_for_window`) and the resource is idle meanwhile
//! ([`MediaStats::idle`]). The rest of a burst stays in the socket, as in
//! Chromium, and an element that does not play reads about that and stops.
//! A finite duration ([`MediaHandle::set_duration`]) turns the window off.
//!
//! **Partial blocks (M16 step 2c).** The block that the job fills is
//! readable up to the bytes that have arrived: a read at the live edge of a
//! stream (or of a slow body) returns what is there instead of waiting for
//! 64 KiB. Each network read adds its bytes under the lock and wakes the
//! readers. The block is the unit of eviction and of the budget only when
//! it is complete; a job that is replaced or cancelled drops its partial
//! block (see [`cache`]).
//!
//! **Failures.** A body that ends or fails before the end of the file is
//! requested again at the block that was not complete, up to three times
//! in a row without a completed block; then the resource fails. A failed
//! resource still serves the blocks that it has. A stream (no `Range`)
//! cannot reopen: an error of its connection (not a clean end of the body)
//! makes the reader wait, as for a slow network, until the load is
//! cancelled (`connection_lost` in [`MediaStats`]); a clean end of the
//! body is the end of the resource.
//!
//! [`size`]: MediaResource::size

mod cache;
mod job;
mod origin;
mod pool;
#[cfg(test)]
mod tests;

use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use log::debug;
use url::Url;

pub use self::cache::BLOCK;
use self::cache::{BLOCK_U64, Cache};
use self::job::Job;
use self::origin::Origins;
pub(crate) use self::pool::MediaPool;
use self::pool::Slot;
use crate::budget::ByteBudget;
use crate::cors::PreflightCache;
use crate::error::NetError;
use crate::fetch::Fetcher;
use crate::request::{Destination, Request};

/// The most bytes of cache for one resource.
pub const ELEMENT_CACHE_BYTES: usize = 64 << 20;

/// The bytes behind the read position that eviction keeps (for short seeks
/// back).
pub const KEEP_BEHIND_BYTES: usize = 8 << 20;

/// The default size of the [`ByteBudget`] that all media resources of a
/// page share.
pub const PAGE_BUDGET_BYTES: usize = 512 << 20;

/// A request that is more than this many blocks (1 MiB) ahead of the
/// running request does not wait for it: it opens a new one.
pub(crate) const FAR_BLOCKS: u64 = (1 << 20) / BLOCK_U64;

/// The least read-ahead target: a smaller one would open a request for each
/// block.
const MIN_READ_AHEAD: u64 = 1 << 20;

/// A `read` that waits this long for a block is logged (debug; M16 step 1a).
const READ_WAIT_LOG: Duration = Duration::from_millis(100);

/// The bit rate that turns seconds of read-ahead into bytes when the size
/// or the duration is not known (ADR 0047 section 5).
const DEFAULT_BYTES_PER_SECOND: f64 = (1 << 20) as f64;

/// How far ahead of its reader the job of a stream of unknown duration (a
/// live stream) reads, in seconds of media (M16 step 3a). Chromium reads
/// about 2.25 s of such a stream, for every `preload`, and leaves the rest
/// in the socket (measured, `docs/live-audio-diagnosis.md` 9.3 and 9.6).
pub const STREAM_WINDOW_SECONDS: f64 = 2.25;

/// The least window of a live stream, in bytes: a read of the demuxer is
/// never smaller than a few of its packets (Chromium's block is 32 KiB).
const STREAM_WINDOW_MIN: u64 = 32 << 10;

/// The most window of a live stream, in bytes: the rate is from the stream's
/// own packets, so a hostile stream (one huge packet, a rate that its headers
/// claim) must not make a window larger than the read-ahead of a file
/// (15 MiB; M16 step 3a fix).
const STREAM_WINDOW_MAX: u64 = 15 << 20;

/// The window of a live stream before the owner has measured its rate
/// ([`MediaHandle::set_stream_rate`]): the demuxer opens the stream with it.
const STREAM_WINDOW_UNKNOWN: u64 = 64 << 10;

/// How much to read ahead of the playback position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReadAhead {
    /// This many bytes.
    Bytes(u64),
    /// This many seconds of media: bytes by the average bit rate (the size
    /// over the duration, [`MediaHandle::set_duration`]), else 1 MiB per
    /// second.
    Seconds(f64),
}

impl ReadAhead {
    /// `preload=auto` and playback: 15 s.
    pub const AUTO: ReadAhead = ReadAhead::Seconds(15.0);
    /// `preload=metadata` after `loadeddata`: 3 s.
    pub const METADATA: ReadAhead = ReadAhead::Seconds(3.0);
}

/// The limits of one resource.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MediaOptions {
    /// The most bytes of cache ([`ELEMENT_CACHE_BYTES`]).
    pub cache_bytes: usize,
    /// The bytes behind the read position that eviction keeps
    /// ([`KEEP_BEHIND_BYTES`]).
    pub keep_behind_bytes: usize,
    /// The read-ahead target at the start ([`ReadAhead::AUTO`]).
    pub read_ahead: ReadAhead,
}

impl Default for MediaOptions {
    fn default() -> Self {
        MediaOptions {
            cache_bytes: ELEMENT_CACHE_BYTES,
            keep_behind_bytes: KEEP_BEHIND_BYTES,
            read_ahead: ReadAhead::AUTO,
        }
    }
}

/// The state of a resource, for the owner and for tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaStats {
    /// The bytes that the cache holds now (blocks and the block being
    /// read).
    pub cached_bytes: usize,
    /// The most bytes that the cache held at one time.
    pub peak_cached_bytes: usize,
    /// The bytes that the network delivered so far, counted as they arrive
    /// (also those that a job discards): it never decreases, also at the
    /// cache's cap, so a stream that delivers moves it (M16 step 2b: an
    /// owner that asks whether the server is quiet, and the time of the
    /// last data for `stalled`).
    pub received_bytes: u64,
    /// The requests sent (HTTP) so far.
    pub requests: u64,
    /// True while a job waits for room in the cache or the page budget.
    pub stalled: bool,
    /// True when the resource can seek (known size).
    pub seekable: bool,
    /// The size in bytes, when known and seekable.
    pub size: Option<u64>,
    /// True when no request runs or waits for a place: the cache holds
    /// what the read-ahead asks for, or all of the resource, or the
    /// resource failed or was cancelled. Always true for a local file and
    /// for bytes in memory (nothing is fetched). The element's `suspend`
    /// event (HTML: the user agent stops fetching) is the first idle.
    pub idle: bool,
    /// True when the connection of a stream failed (an error, not the end
    /// of the body). A read at the end of the received bytes then waits
    /// until the load is cancelled, as for a slow network (M16 step 2c;
    /// Chromium reconnects and fires no `error`). `idle` is false.
    pub connection_lost: bool,
    /// The first byte that the cache holds, for a resource that cannot seek
    /// (a stream): 0 until the cache evicted its oldest blocks; the bytes
    /// before it are gone (M16 step 3b1). Always 0 for a seekable resource.
    pub cache_start: u64,
}

impl MediaStats {
    /// The state of a resource that is not fetched (a file, bytes in
    /// memory, a failed resource): idle, nothing cached or received.
    fn local(seekable: bool, size: Option<u64>) -> MediaStats {
        MediaStats {
            cached_bytes: 0,
            peak_cached_bytes: 0,
            received_bytes: 0,
            requests: 0,
            stalled: false,
            seekable,
            size,
            idle: true,
            connection_lost: false,
            cache_start: 0,
        }
    }
}

/// Where the resource is.
#[derive(Debug, Clone)]
pub(crate) enum Status {
    /// The first request is on its way.
    Opening,
    Ready,
    Failed(Arc<NetError>),
}

/// How the first response opened the resource.
#[derive(Debug, Clone, Copy)]
pub(crate) enum FirstResponse {
    /// A 206 with the total, or a 200 that claims ranges (`ignores_range`).
    Seekable {
        size: u64,
        ignores_range: bool,
    },
    Stream,
}

/// The place of the running job in the state.
pub(crate) struct JobInfo {
    /// The block that the job reads next (for the check of the reader's
    /// position against the job's).
    pub(crate) cur: u64,
    /// The job reads a whole body from byte 0 (a server that ignores
    /// `Range`): a block ahead of `cur` of any distance is reached by
    /// reading on, so a far block does not replace the job.
    pub(crate) sequential: bool,
    /// Its place in the pool, when it has started.
    pub(crate) slot: Option<Arc<Slot>>,
}

/// What the resource shares between the reader and the fetch job.
pub(crate) struct State {
    pub(crate) status: Status,
    pub(crate) seekable: bool,
    /// The server answered the first request with 200, `Accept-Ranges:
    /// bytes` and a `Content-Length`: it ignores `Range`, and a later
    /// request gets the whole body.
    pub(crate) ignores_range: bool,
    /// The size, for a seekable resource.
    pub(crate) size: Option<u64>,
    /// Where the bytes end, when known (the size; for a stream, where the
    /// body ended).
    pub(crate) end: Option<u64>,
    pub(crate) cache: Cache,
    /// The read position of the reader that moved last.
    pub(crate) pos: u64,
    pub(crate) cancelled: bool,
    pub(crate) job: Option<JobInfo>,
    /// The number of the current job; a job of another number is stale.
    pub(crate) epoch: u64,
    read_ahead: ReadAhead,
    duration: Option<f64>,
    /// The URL of the later requests: the final URL of the first one.
    pub(crate) final_url: Url,
    /// What the responses said about the origin of the resource.
    pub(crate) origins: Origins,
    pub(crate) requests: u64,
    pub(crate) stalled: bool,
    /// Bytes of a body from byte 0 (a server that ignores `Range`) that the
    /// job read and discarded to reach the block that the reader needs: the
    /// count of the current seek, bounded by [`MAX_DISCARDED_BYTES`]. A
    /// seek that opens a new request starts it at 0; the reopening after a
    /// failed read goes on counting.
    pub(crate) discarded: u64,
    /// The connection of a stream failed (not a clean end of the body): the
    /// reader waits as for a slow network until the load is cancelled.
    pub(crate) connection_lost: bool,
    /// The bytes a second of a stream of unknown duration takes, as the
    /// owner measured them ([`MediaHandle::set_stream_rate`]).
    pub(crate) stream_rate: Option<f64>,
    /// The job of a stream waits because the cache holds the window ahead of
    /// the reader: the network is idle (`MediaStats::idle`).
    pub(crate) window_full: bool,
    /// The bytes that the bodies of the resource gave, summed over all its
    /// bodies, and the time that the network reads of them took (not the
    /// waits for room): the rate of the server over its whole life, for the
    /// seeks of a server that ignores `Range` (`Inner::wait_reach`).
    pub(crate) body_bytes: u64,
    pub(crate) body_time: Duration,
}

/// The most seconds that a seek far ahead of a body from byte 0 (a server
/// that ignores `Range`) may take to read and discard the bytes up to its
/// target, at the rate that the server shows (M16 step 3b2). A longer wait
/// is a hang for the reader: a fast server passes (a file of 600 MB at 60
/// MB/s), a server that sends at the pace of the media (a live recording
/// behind a `Content-Length`: hours) fails at once. The demuxer's probe of a
/// tag at the end of the file then fails, and it reads on.
const REACH_MAX_SECONDS: f64 = 10.0;

/// The rate of a body that is being read is that of a sample that ends at
/// this many bytes (a fast server) or this much wall time (a slow one). A
/// server that sends at the pace of the media starts with a burst (20 s of
/// media at 20 times the pace, in the probe cases: 1 s), and the probe of a
/// tag at the end comes 100 ms after the open (6,000 bytes read): the rate of
/// the whole body so far, or of a short sample, is the rate of the burst. The
/// second half of a sample of 2 s is after the burst. A burst larger than
/// the byte limit counts as a fast server (the bound of
/// [`MAX_DISCARDED_BYTES`] still holds).
const REACH_SAMPLE_BYTES: u64 = 4 << 20;
const REACH_SAMPLE_WAIT: Duration = Duration::from_secs(2);

/// The most bytes that a job may read and discard to reach the block that
/// the reader needs, on a server that ignores `Range`: the bound is per
/// seek, not per resource, so a page that scrubs in a large file keeps
/// working (as in Chromium, which reads on). A server that claims a length
/// that it does not have then costs a bounded amount of bandwidth per seek;
/// a seek that needs more fails the resource. It applies to a resource
/// without a known size as well.
pub const MAX_DISCARDED_BYTES: u64 = 256 << 20;

impl State {
    /// Starts a new epoch: the job of the old one is stale. The block that
    /// it fills is dropped now, so that no block that did not complete is
    /// ever read as a complete one, and a stale job never touches the cache.
    fn next_epoch(&mut self) {
        self.epoch += 1;
        self.window_full = false;
        self.cache.drop_partial();
    }

    /// The first response arrived.
    pub(crate) fn apply_first(&mut self, url: &Url, response: FirstResponse) {
        self.final_url = url.clone();
        match response {
            FirstResponse::Seekable {
                size,
                ignores_range,
            } => {
                self.seekable = true;
                self.ignores_range = ignores_range;
                self.size = Some(size);
                self.end = Some(size);
            }
            FirstResponse::Stream => self.seekable = false,
        }
        self.status = Status::Ready;
    }

    /// The read-ahead target in bytes.
    fn target_bytes(&self) -> u64 {
        let wanted = match self.read_ahead {
            ReadAhead::Bytes(bytes) => bytes,
            ReadAhead::Seconds(seconds) => {
                let rate = match (self.size, self.duration) {
                    (Some(size), Some(duration)) if duration > 0.0 => size as f64 / duration,
                    _ => DEFAULT_BYTES_PER_SECOND,
                };
                let bytes = seconds.max(0.0) * rate;
                if bytes.is_finite() {
                    bytes as u64
                } else {
                    u64::MAX
                }
            }
        };
        let most = self.cache.limit().saturating_sub(self.cache.keep_behind()) as u64;
        wanted.max(MIN_READ_AHEAD).min(most.max(BLOCK_U64))
    }

    /// How many bytes a job reads ahead of the reader when the resource is a
    /// live stream: no size, no ranges, and no duration (the owner tells a
    /// finite duration when the demuxer found one). `None` for the other
    /// resources, which read ahead as [`ReadAhead`] says. The window is
    /// [`STREAM_WINDOW_SECONDS`] of media by the measured rate, at least
    /// [`STREAM_WINDOW_MIN`] bytes and at most [`STREAM_WINDOW_MAX`] (M16
    /// step 3a).
    pub(crate) fn stream_window(&self) -> Option<u64> {
        if !self.is_live_stream() {
            return None;
        }
        Some(match self.stream_rate {
            Some(rate) if rate.is_finite() && rate > 0.0 => {
                // (A cast of a float saturates.)
                ((rate * STREAM_WINDOW_SECONDS) as u64).clamp(STREAM_WINDOW_MIN, STREAM_WINDOW_MAX)
            }
            _ => STREAM_WINDOW_UNKNOWN,
        })
    }

    /// Where a new reader starts (M16 step 3b1): byte 0, or, for a resource
    /// that cannot seek (a stream), the first byte that the cache still
    /// holds. A stream cannot fetch what the cache evicted (a limit of 64
    /// MiB, 35 minutes at 256 kbit/s), so a reader that started at byte 0
    /// would wait for ever at the missing block.
    pub(crate) fn start_offset(&self) -> u64 {
        if self.seekable {
            return 0;
        }
        self.cache.first_byte().unwrap_or(0)
    }

    /// Whether the reader of a stream can go back to the byte `pos`: the
    /// cache holds everything from there to the reader's position.
    fn can_go_back(&mut self, pos: u64) -> bool {
        let reader = self.pos;
        let held = |&(start, end): &(u64, u64)| start <= pos && reader <= end;
        pos <= reader && self.cache.byte_ranges().iter().any(held)
    }

    /// Whether the resource is a live stream for the byte source: no size,
    /// no ranges, no duration (the owner tells a finite duration when the
    /// demuxer found one). The element's `is_live` makes the same
    /// distinction (`Element::is_live`: no duration, a source that cannot
    /// seek, and no size).
    pub(crate) fn is_live_stream(&self) -> bool {
        !self.seekable && self.size.is_none() && self.duration.is_none()
    }

    /// The block where a request should run now, or `None` when the cache
    /// holds enough: the first block from the reader's position that is not
    /// cached, when the reader waits for it or the cache ahead is below the
    /// threshold (the target while a job runs, half of it before one
    /// starts).
    pub(crate) fn desired(&self, running: bool) -> Option<u64> {
        let pos = self.pos;
        if self.end.is_some_and(|end| pos >= end) {
            return None;
        }
        let first_missing = self.cache.first_missing(pos / BLOCK_U64);
        let missing_at = first_missing * BLOCK_U64;
        if self.end.is_some_and(|end| missing_at >= end) {
            return None;
        }
        let ahead = missing_at.saturating_sub(pos);
        let target = self.target_bytes();
        let threshold = if running { target } else { target / 2 };
        (missing_at <= pos || ahead < threshold).then_some(first_missing)
    }

    /// The bytes that the job must read and discard to reach the byte `pos`
    /// of a server that ignores `Range` (M16 step 3b2), or `None` when the
    /// seek needs none (a server that honours `Range`: a request reaches any
    /// block; a target in the cache, past the end, or in the next block of
    /// the running body). The first block from `pos` that the cache lacks is
    /// read in the running body when it is not past that block, else in a new
    /// body from byte 0. A distance of any size is a wait, as the rate says:
    /// a recording of 60 s that the server sends at its pace is 720 kB.
    fn reach_distance(&self, pos: u64) -> Option<u64> {
        if !self.ignores_range {
            return None;
        }
        let block = self.cache.first_missing(pos / BLOCK_U64);
        if self.end.is_some_and(|end| block * BLOCK_U64 >= end) {
            return None;
        }
        let from = match &self.job {
            Some(job) if job.cur <= block => job.cur,
            _ => 0,
        };
        (block > from + 1).then(|| (block - from) * BLOCK_U64)
    }

    /// Decides whether a job must start or restart for the reader's
    /// position. The work is returned, not done: the caller runs it after it
    /// has released the lock.
    fn plan(&mut self, inner: &Arc<Inner>) -> Action {
        let mut action = Action::default();
        if self.cancelled || !matches!(self.status, Status::Ready) {
            return action;
        }
        let Some(want) = self.desired(self.job.is_some()) else {
            return action;
        };
        match &self.job {
            // A stream cannot reopen: its job reads on, and none starts.
            Some(_) | None if !self.seekable => return action,
            // A far block (behind the job, or more than `FAR_BLOCKS` ahead)
            // replaces the job at once. The job repeats the check on its
            // own body (`job.rs`, `work`) because the reader's position
            // changes between two `plan` calls. Each check alone keeps the
            // result right (a mutation test shows it); both stay, so a job
            // never reads a far block through a body that cannot reach it
            // cheaply, whichever side sees the move first.
            Some(job) if job.cur <= want && want - job.cur <= FAR_BLOCKS => return action,
            // A body from byte 0 reaches any block ahead by reading on.
            Some(job) if job.sequential && job.cur <= want => return action,
            Some(job) => action.release.clone_from(&job.slot),
            None => {}
        }
        self.next_epoch();
        self.job = Some(JobInfo {
            cur: want,
            sequential: false,
            slot: None,
        });
        action.spawn = Some(Job::new(Arc::clone(inner), self.epoch, false));
        action
    }
}

/// What a read found at its position.
enum Found {
    /// This many bytes, copied.
    Bytes(usize),
    /// The last block ended at this byte.
    End(u64),
    /// The position is at the end of the bytes that have arrived.
    Edge,
}

/// Work that the lock holder hands to its caller.
#[derive(Default)]
struct Action {
    spawn: Option<Job>,
    release: Option<Arc<Slot>>,
}

/// The core of a network resource.
pub(crate) struct Inner {
    state: Mutex<State>,
    /// Signals the reader: a block, the end, a failure, the first response.
    pub(crate) reader_cv: Condvar,
    /// Signals the job: the reader consumed, a new target, a cancel.
    pub(crate) job_cv: Condvar,
    pub(crate) fetcher: Arc<dyn Fetcher>,
    pub(crate) preflights: PreflightCache,
    /// The request of the resource; the jobs add `Range`.
    pub(crate) template: Request,
    pool: Arc<MediaPool>,
    /// The owner's wake-up ([`MediaHandle::set_notify`]).
    owner: Mutex<Option<OwnerNotify>>,
    /// The bytes that the network delivered ([`MediaStats::received_bytes`]);
    /// outside the lock, so that the job counts each read without it.
    received: AtomicU64,
}

/// A callback that tells the owner of a resource that its state changed.
pub type OwnerNotify = Arc<dyn Fn() + Send + Sync>;

impl Inner {
    pub(crate) fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Counts `n` bytes that the network delivered ([`MediaStats::received_bytes`]).
    pub(crate) fn count_received(&self, n: usize) {
        self.received.fetch_add(n as u64, Ordering::Relaxed);
    }

    /// Wakes the reader and the owner: a block, the end, a failure, the
    /// first response, or the end of a job.
    pub(crate) fn signal(&self) {
        self.reader_cv.notify_all();
        let notify = self
            .owner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(notify) = notify {
            notify();
        }
    }

    /// Starts the job that sends the first request.
    fn start(self: &Arc<Self>) {
        let job = Self::first_job(self, &mut self.lock());
        self.pool.submit(Box::new(move |slot| job.run(slot)));
    }

    /// The job that sends the first request, as the current job of `st`.
    fn first_job(this: &Arc<Self>, st: &mut State) -> Job {
        st.next_epoch();
        st.job = Some(JobInfo {
            cur: 0,
            sequential: false,
            slot: None,
        });
        Job::new(Arc::clone(this), st.epoch, true)
    }

    /// Undoes a cancel. A resource that was cancelled while the first
    /// request was on its way is still `Opening` and has no job (the cancel
    /// made that job stale): the first request starts again. Otherwise the
    /// next read starts the job that its position needs.
    fn resume(self: &Arc<Self>) {
        let job = {
            let mut st = self.lock();
            st.cancelled = false;
            (matches!(st.status, Status::Opening) && st.job.is_none())
                .then(|| Self::first_job(self, &mut st))
        };
        if let Some(job) = job {
            self.pool.submit(Box::new(move |slot| job.run(slot)));
        }
    }

    /// The last owner is gone: frees the cache at once, also when a job
    /// thread that waits for the network still holds `Inner` (the page's
    /// budget gets the bytes back now, not when that thread ends).
    fn discard(&self) {
        self.lock().cache.close();
    }

    /// Starts or restarts the job that the reader's position needs; returns
    /// the lock again.
    fn kick<'a>(self: &'a Arc<Self>, mut st: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        let action = st.plan(self);
        if action.spawn.is_none() && action.release.is_none() {
            return st;
        }
        drop(st);
        if let Some(slot) = action.release {
            self.pool.release(&slot);
        }
        if let Some(job) = action.spawn {
            self.pool.submit(Box::new(move |slot| job.run(slot)));
        }
        self.lock()
    }

    fn cancel(&self) {
        let slot = {
            let mut st = self.lock();
            st.cancelled = true;
            // The running job is stale for good: a `resume` must not revive
            // a job that sits in a network call (it starts a new one).
            st.next_epoch();
            st.job.take().and_then(|job| job.slot)
        };
        self.reader_cv.notify_all();
        self.job_cv.notify_all();
        if let Some(slot) = slot {
            self.pool.release(&slot);
        }
    }

    fn wait_opened<'a>(&'a self, mut st: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        while matches!(st.status, Status::Opening) && !st.cancelled {
            st = self
                .reader_cv
                .wait(st)
                .unwrap_or_else(PoisonError::into_inner);
        }
        st
    }

    fn read(self: &Arc<Self>, pos: &mut u64, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let mut st = self.lock();
        // When this read began to wait for a block (debug log, M16 step 1a).
        let mut waiting_since: Option<Instant> = None;
        loop {
            if st.cancelled {
                return Err(cancelled());
            }
            if matches!(st.status, Status::Opening) {
                st = self.wait_opened(st);
                continue;
            }
            if st.end.is_some_and(|end| *pos >= end) {
                return Ok(0);
            }
            let (index, offset) = (*pos / BLOCK_U64, (*pos % BLOCK_U64) as usize);
            // The bytes at the position: of a complete block, or of the
            // partial block up to what has arrived (M16 step 2c).
            let found = st.cache.readable(index).map(|(block, complete)| {
                match block.get(offset..).filter(|rest| !rest.is_empty()) {
                    Some(rest) => {
                        let n = rest.len().min(buf.len());
                        buf[..n].copy_from_slice(&rest[..n]);
                        Found::Bytes(n)
                    }
                    // A complete block shorter than `BLOCK` is the last one.
                    None if complete => Found::End(index * BLOCK_U64 + block.len() as u64),
                    // The reader is at the live edge: wait for more bytes.
                    None => Found::Edge,
                }
            });
            match found {
                Some(Found::Bytes(n)) => {
                    if let Some(since) = waiting_since
                        && since.elapsed() >= READ_WAIT_LOG
                    {
                        debug!(
                            "media read waited {} ms for the bytes at {} (cache {} B)",
                            since.elapsed().as_millis(),
                            *pos,
                            st.cache.reserved(),
                        );
                    }
                    *pos += n as u64;
                    st.pos = *pos;
                    let st = self.kick(st);
                    drop(st);
                    self.job_cv.notify_all();
                    return Ok(n);
                }
                Some(Found::End(end)) => {
                    st.end.get_or_insert(end);
                    return Ok(0);
                }
                Some(Found::Edge) | None => {}
            }
            if let Status::Failed(error) = &st.status {
                return Err(io::Error::other(error.to_string()));
            }
            st.pos = *pos;
            st = self.kick(st);
            waiting_since.get_or_insert_with(Instant::now);
            st = self
                .reader_cv
                .wait(st)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Whether reads from `pos` give `min_bytes` bytes without waiting for
    /// the network (M16 step 2e): the bytes of the complete blocks and of the
    /// partial block up to what has arrived, in a row from `pos`; or `pos`
    /// reaches the end of the resource within them, or a read fails at once
    /// (cancelled, failed). False while the first response is on its way and
    /// at the end of the bytes that have arrived when fewer than `min_bytes`
    /// are left. It starts no job: a read that waits does.
    fn ready_at(&self, pos: u64, min_bytes: usize) -> bool {
        let st = self.lock();
        if st.cancelled || matches!(st.status, Status::Failed(_)) {
            return true;
        }
        if matches!(st.status, Status::Opening) {
            return false;
        }
        let mut have = 0usize;
        let mut at = pos;
        while have < min_bytes {
            if st.end.is_some_and(|end| at >= end) {
                return true;
            }
            let (index, offset) = (at / BLOCK_U64, (at % BLOCK_U64) as usize);
            let Some((block, complete)) = st.cache.readable(index) else {
                return false;
            };
            let rest = block.len().saturating_sub(offset);
            if rest == 0 {
                // A complete block that is shorter than `BLOCK` is the last.
                return complete;
            }
            have += rest;
            at += rest as u64;
            if !complete {
                break;
            }
            if block.len() < BLOCK {
                // The last block of the resource: its end is the end of
                // the bytes (also when `st.end` is not known yet).
                return true;
            }
        }
        have >= min_bytes
    }

    fn seek(self: &Arc<Self>, pos: u64) -> io::Result<u64> {
        let mut st = self.wait_opened(self.lock());
        if st.cancelled {
            return Err(cancelled());
        }
        if let Status::Failed(error) = &st.status {
            return Err(io::Error::other(error.to_string()));
        }
        if !st.seekable && !st.can_go_back(pos) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "the server does not support range requests: the resource cannot seek",
            ));
        }
        debug!(
            "media {}: seek to {pos} (size {:?}, reader at {})",
            st.final_url, st.size, st.pos
        );
        let mut st = self.wait_reach(st, pos)?;
        st.pos = pos;
        drop(self.kick(st));
        Ok(pos)
    }

    /// Fails a seek that a server which ignores `Range` cannot serve in a
    /// short time ([`State::reach_distance`] over the rate of the server,
    /// [`REACH_MAX_SECONDS`]; M16 step 3b2). The failure is the seek's: the
    /// position stays, the job and its body go on, and the reader reads on
    /// from where it was (the demuxer's probe of a tag at the end of the file
    /// fails and the demuxer opens without it).
    ///
    /// The rate is that of a sample that begins now, while the job reads: at
    /// [`REACH_SAMPLE_BYTES`] bytes in the sample (a fast server) the rate of
    /// the sample; else after [`REACH_SAMPLE_WAIT`] the rate of its second
    /// half (a burst of a paced body, which the probe of a tag meets 100 ms
    /// after the open, does not count). A job that does not read (the cache
    /// holds enough, or it ended) has read for a long time already: the rate
    /// of all its reads then.
    fn wait_reach<'a>(
        &'a self,
        mut st: MutexGuard<'a, State>,
        pos: u64,
    ) -> io::Result<MutexGuard<'a, State>> {
        let began = Instant::now();
        let before = st.body_bytes;
        // The time and the byte count at the middle of the sample.
        let mut mid: Option<(Duration, u64)> = None;
        loop {
            if st.cancelled {
                return Err(cancelled());
            }
            let Some(distance) = st.reach_distance(pos) else {
                return Ok(st);
            };
            let sampled = st.body_bytes.saturating_sub(before);
            let waited = began.elapsed();
            if mid.is_none() && waited >= REACH_SAMPLE_WAIT / 2 {
                mid = Some((waited, st.body_bytes));
            }
            let rate = if st.job.is_none() || st.stalled {
                let time = st.body_time.as_secs_f64();
                if time > 0.0 {
                    st.body_bytes as f64 / time
                } else if st.body_bytes > 0 {
                    f64::INFINITY
                } else {
                    0.0
                }
            } else if sampled >= REACH_SAMPLE_BYTES {
                sampled as f64 / waited.as_secs_f64()
            } else if let Some((at, bytes)) = mid
                && waited >= REACH_SAMPLE_WAIT
            {
                st.body_bytes.saturating_sub(bytes) as f64 / waited.saturating_sub(at).as_secs_f64()
            } else {
                let until = if mid.is_none() {
                    REACH_SAMPLE_WAIT / 2
                } else {
                    REACH_SAMPLE_WAIT
                };
                st = self
                    .reader_cv
                    .wait_timeout(st, until.saturating_sub(waited))
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
                continue;
            };
            let seconds = distance as f64 / rate;
            if seconds <= REACH_MAX_SECONDS {
                return Ok(st);
            }
            debug!(
                "media {}: the seek to {pos} needs {distance} B read and discarded, {seconds:.0} s at {rate:.0} B/s: failed",
                st.final_url
            );
            return Err(io::Error::other(
                "the server ignores Range and sends too slowly to reach the target of the seek",
            ));
        }
    }

    fn size(&self) -> Option<u64> {
        let st = self.wait_opened(self.lock());
        if st.cancelled || !matches!(st.status, Status::Ready) {
            return None;
        }
        st.seekable.then_some(st.size).flatten()
    }

    fn stats(&self) -> MediaStats {
        let st = self.lock();
        MediaStats {
            cached_bytes: st.cache.reserved(),
            peak_cached_bytes: st.cache.peak(),
            received_bytes: self.received.load(Ordering::Relaxed),
            requests: st.requests,
            stalled: st.stalled,
            seekable: st.seekable,
            size: st.size,
            // A lost stream has no job but still waits (it is not idle). The
            // job of a live stream that holds the window waits for its
            // reader: the network is idle.
            idle: (st.job.is_none() || st.window_full) && !st.connection_lost,
            connection_lost: st.connection_lost,
            cache_start: st.start_offset(),
        }
    }
}

fn cancelled() -> io::Error {
    // Not `Interrupted`: callers retry that.
    io::Error::new(
        io::ErrorKind::ConnectionAborted,
        "the media load was cancelled",
    )
}

enum Kind {
    Net(Arc<Inner>),
    File { file: File, size: u64 },
    Memory(Arc<[u8]>),
    Failed(Arc<NetError>),
}

/// What a resource and its handles share.
struct Control {
    kind: Kind,
    /// Cancelled (for the kinds without a state of their own).
    cancelled: AtomicBool,
}

impl Control {
    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        if let Kind::Net(inner) = &self.kind {
            inner.cancel();
        }
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        self.cancel();
        // `cancel` keeps the cache (a `resume` uses it); the last owner is
        // gone, so free it.
        if let Kind::Net(inner) = &self.kind {
            inner.discard();
        }
    }
}

/// A media resource for one reader: blocking `read`, `seek` and `size`
/// (the calls of `swb_media::ByteSource`). Create it with
/// [`Loader::open_media`](crate::Loader::open_media). It is `Send`: the
/// demux thread owns it.
pub struct MediaResource {
    control: Arc<Control>,
    pos: u64,
    /// `pos`, copied after each `read` and `seek`, for [`ReadyProbe`]s (they
    /// run on the same thread between two reads, but outside the reader).
    shared_pos: Arc<AtomicU64>,
    /// The byte where this reader began ([`MediaResource::start_offset`]).
    start: u64,
}

/// A function that tells whether the next reads of a resource give enough
/// bytes without waiting for the network ([`MediaResource::ready_probe`]).
pub type ReadyProbe = Arc<dyn Fn() -> bool + Send + Sync>;

/// The owner's handle to a resource: cancel from any thread, the read-ahead,
/// the state, and more readers. Dropping the last handle and reader
/// cancels the resource.
#[derive(Clone)]
pub struct MediaHandle {
    control: Arc<Control>,
}

impl MediaResource {
    fn new(kind: Kind) -> MediaResource {
        MediaResource {
            control: Arc::new(Control {
                kind,
                cancelled: AtomicBool::new(false),
            }),
            pos: 0,
            shared_pos: Arc::new(AtomicU64::new(0)),
            start: 0,
        }
    }

    /// The byte where this reader began: 0, or for a reader that
    /// [`MediaHandle::reader`] made over the cache of a stream that evicted
    /// its oldest blocks, the first byte that the cache held then. The bytes
    /// of the stream before it are lost; the position of the stream
    /// (`time of this byte`) is for the owner to work out.
    pub fn start_offset(&self) -> u64 {
        self.start
    }

    /// A resource over bytes in memory (`blob:` URLs, tests): seekable, with
    /// a size.
    pub fn from_bytes(data: impl Into<Arc<[u8]>>) -> MediaResource {
        MediaResource::new(Kind::Memory(data.into()))
    }

    /// A resource that failed to open: every call fails with `error`.
    pub(crate) fn failed(error: NetError) -> MediaResource {
        MediaResource::new(Kind::Failed(Arc::new(error)))
    }

    /// A seekable resource over the file at `path`.
    pub(crate) fn from_file(file: File, size: u64) -> MediaResource {
        MediaResource::new(Kind::File { file, size })
    }

    /// A network resource; sends the first request on the pool.
    pub(crate) fn network(
        request: Request,
        fetcher: Arc<dyn Fetcher>,
        pool: Arc<MediaPool>,
        budget: Arc<ByteBudget>,
        options: MediaOptions,
    ) -> MediaResource {
        let inner = Arc::new(Inner {
            state: Mutex::new(State {
                status: Status::Opening,
                seekable: false,
                ignores_range: false,
                size: None,
                end: None,
                cache: Cache::new(options.cache_bytes, options.keep_behind_bytes, budget),
                pos: 0,
                cancelled: false,
                job: None,
                epoch: 0,
                read_ahead: options.read_ahead,
                duration: None,
                final_url: request.url.clone(),
                origins: Origins::default(),
                requests: 0,
                stalled: false,
                discarded: 0,
                connection_lost: false,
                stream_rate: None,
                window_full: false,
                body_bytes: 0,
                body_time: Duration::ZERO,
            }),
            reader_cv: Condvar::new(),
            job_cv: Condvar::new(),
            fetcher,
            preflights: PreflightCache::new(),
            template: request,
            pool,
            owner: Mutex::new(None),
            received: AtomicU64::new(0),
        });
        inner.start();
        MediaResource::new(Kind::Net(inner))
    }

    /// The handle for the owner.
    pub fn handle(&self) -> MediaHandle {
        MediaHandle {
            control: Arc::clone(&self.control),
        }
    }

    /// Reads up to `buf.len()` bytes at the position; `Ok(0)` at the end.
    /// Blocks until a block is there, the end, a failure or a cancel.
    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let control = Arc::clone(&self.control);
        match &control.kind {
            Kind::Net(inner) => {
                let result = inner.read(&mut self.pos, buf);
                self.shared_pos.store(self.pos, Ordering::Relaxed);
                result
            }
            Kind::File { file, .. } => {
                if control.cancelled.load(Ordering::Relaxed) {
                    return Err(cancelled());
                }
                let n = file.read_at(buf, self.pos)?;
                self.pos += n as u64;
                Ok(n)
            }
            Kind::Memory(data) => {
                if control.cancelled.load(Ordering::Relaxed) {
                    return Err(cancelled());
                }
                let start = usize::try_from(self.pos).unwrap_or(usize::MAX);
                let rest = data.get(start..).unwrap_or_default();
                let n = rest.len().min(buf.len());
                buf[..n].copy_from_slice(&rest[..n]);
                self.pos += n as u64;
                Ok(n)
            }
            Kind::Failed(error) => Err(io::Error::other(error.to_string())),
        }
    }

    /// Moves to the byte `pos` and returns it. Fails for a stream (a server
    /// without `Range`), except back to a byte from which the cache holds
    /// all that was read (the demuxer of an MP4 file whose index is at its
    /// end). A position past the end reads nothing.
    pub fn seek(&mut self, pos: u64) -> io::Result<u64> {
        let control = Arc::clone(&self.control);
        match &control.kind {
            Kind::Net(inner) => {
                inner.seek(pos)?;
            }
            Kind::File { .. } | Kind::Memory(_) => {
                if control.cancelled.load(Ordering::Relaxed) {
                    return Err(cancelled());
                }
            }
            Kind::Failed(error) => return Err(io::Error::other(error.to_string())),
        }
        self.pos = pos;
        self.shared_pos.store(pos, Ordering::Relaxed);
        Ok(pos)
    }

    /// A function that tells whether the next reads of this reader give
    /// `min_bytes` bytes without waiting for the network (M16 step 2e; see
    /// `Inner::ready_at`): the bytes are there (also those of a block that
    /// is still arriving), the end is within them, or a read fails at once.
    /// It may run on any thread, but it follows the position of this
    /// reader; `None` for a resource that never waits (a file, bytes in
    /// memory, a failed one).
    pub fn ready_probe(&self, min_bytes: usize) -> Option<ReadyProbe> {
        let Kind::Net(inner) = &self.control.kind else {
            return None;
        };
        let inner = Arc::clone(inner);
        let pos = Arc::clone(&self.shared_pos);
        Some(Arc::new(move || {
            inner.ready_at(pos.load(Ordering::Relaxed), min_bytes)
        }))
    }

    /// The size in bytes, when known and the resource can seek. Waits for
    /// the first response of a network resource. `None` makes the demuxer
    /// read the resource as a stream.
    pub fn size(&mut self) -> Option<u64> {
        match &self.control.kind {
            Kind::Net(inner) => inner.size(),
            Kind::File { size, .. } => Some(*size),
            Kind::Memory(data) => Some(data.len() as u64),
            Kind::Failed(_) => None,
        }
    }

    /// Cancels the resource (see [`MediaHandle::cancel`]).
    pub fn cancel(&self) {
        self.control.cancel();
    }
}

impl MediaHandle {
    /// Cancels the resource from any thread: the running request is dropped,
    /// a blocked `read` or `seek` returns an error at once, and later calls
    /// fail. The cache stays until the last handle and reader are dropped.
    /// A request that waits for the server ends when the server answers or
    /// the time limit of the request passes; it no longer holds a place in
    /// the media pool.
    pub fn cancel(&self) {
        debug!("media resource cancelled");
        self.control.cancel();
    }

    /// Undoes [`MediaHandle::cancel`] for a resource that was cancelled and
    /// is read again (a suspended pipeline that opens again): new readers
    /// get the cache and the next request opens where they read.
    pub fn resume(&self) {
        self.control.cancelled.store(false, Ordering::Relaxed);
        if let Kind::Net(inner) = &self.control.kind {
            inner.resume();
        }
    }

    /// A new reader over the same cache, at position 0; for a stream
    /// (a resource that cannot seek) whose cache evicted its oldest blocks, at
    /// the first byte that the cache holds ([`MediaResource::start_offset`],
    /// M16 step 3b1).
    ///
    /// For a stream the read position of the state moves to that start at
    /// once, under the same lock: until the new reader's first read the job
    /// would otherwise evict by the old reader's position, and the block at
    /// the start could go (a stream cannot fetch it again, so the first read
    /// would wait for ever). The old reader, if it is still read, moves the
    /// position again with its next read (a reopened demuxer reads only the
    /// new reader).
    pub fn reader(&self) -> MediaResource {
        let start = match &self.control.kind {
            Kind::Net(inner) => {
                let mut st = inner.lock();
                let start = st.start_offset();
                if !st.seekable {
                    st.pos = start;
                }
                start
            }
            _ => 0,
        };
        MediaResource {
            control: Arc::clone(&self.control),
            pos: start,
            shared_pos: Arc::new(AtomicU64::new(start)),
            start,
        }
    }

    /// Sets the read-ahead target.
    pub fn set_read_ahead(&self, read_ahead: ReadAhead) {
        if let Kind::Net(inner) = &self.control.kind {
            let mut st = inner.lock();
            st.read_ahead = read_ahead;
            let st = inner.kick(st);
            drop(st);
            inner.job_cv.notify_all();
        }
    }

    /// Sets the callback that the resource's jobs call (from a pool
    /// thread) when a block arrives, a job ends or the resource fails.
    /// The element wakes its page with it. It must not block and must not
    /// call back into the resource.
    pub fn set_notify(&self, notify: OwnerNotify) {
        if let Kind::Net(inner) = &self.control.kind {
            *inner.owner.lock().unwrap_or_else(PoisonError::into_inner) = Some(notify);
        }
    }

    /// Tells the duration in seconds, for [`ReadAhead::Seconds`]. A resource
    /// without a size and ranges that has a duration is no live stream: its
    /// job reads ahead as the read-ahead says, not by the window.
    pub fn set_duration(&self, seconds: Option<f64>) {
        if let Kind::Net(inner) = &self.control.kind {
            inner.lock().duration = seconds.filter(|s| s.is_finite() && *s > 0.0);
            inner.job_cv.notify_all();
        }
    }

    /// Tells the bytes that a second of a live stream takes (the owner
    /// measures it from the packets that the demuxer read). The window of the
    /// job ([`STREAM_WINDOW_SECONDS`]) follows it.
    pub fn set_stream_rate(&self, bytes_per_second: Option<f64>) {
        if let Kind::Net(inner) = &self.control.kind {
            let mut st = inner.lock();
            if st.stream_rate != bytes_per_second {
                st.stream_rate = bytes_per_second;
                drop(st);
                inner.job_cv.notify_all();
            }
        }
    }

    /// The runs of bytes that the cache holds, `(start, end)` in order
    /// (`buffered` of a file, M16 step 3a). Empty for a resource without a
    /// cache (a file or bytes in memory).
    pub fn cached_ranges(&self) -> Vec<(u64, u64)> {
        match &self.control.kind {
            Kind::Net(inner) => inner.lock().cache.byte_ranges().to_vec(),
            _ => Vec::new(),
        }
    }

    /// The URL that the bytes come from: the URL of the request after the
    /// redirects of the first response (before that response, the URL of
    /// the request). `None` for a resource without a request (a file, bytes
    /// in memory, a failed open).
    pub fn final_url(&self) -> Option<Url> {
        match &self.control.kind {
            Kind::Net(inner) => Some(inner.lock().final_url.clone()),
            _ => None,
        }
    }

    /// Whether the document of the request may read every response that the
    /// resource got so far (HTML "CORS-same-origin"), after the redirects of
    /// each request: false from the first response without CORS of another
    /// origin, and from a response that was refused because it mixed origins
    /// (see the module [`origin`]), and it never becomes true again. `None`
    /// for a resource without requests (a file, bytes in memory, a failed
    /// open): the caller decides by the URL.
    pub fn cors_same_origin(&self) -> Option<bool> {
        match &self.control.kind {
            Kind::Net(inner) => Some(inner.lock().origins.cors_same_origin()),
            _ => None,
        }
    }

    /// The state of the cache and the requests.
    pub fn stats(&self) -> MediaStats {
        match &self.control.kind {
            Kind::Net(inner) => inner.stats(),
            Kind::File { size, .. } => MediaStats::local(true, Some(*size)),
            Kind::Memory(data) => MediaStats::local(true, Some(data.len() as u64)),
            Kind::Failed(_) => MediaStats::local(false, None),
        }
    }

    /// The error that failed the resource, if one did: the status of the
    /// first response (`Status(404)`), a failed CORS check, a connection
    /// error.
    pub fn error(&self) -> Option<Arc<NetError>> {
        match &self.control.kind {
            Kind::Net(inner) => match &inner.lock().status {
                Status::Failed(error) => Some(Arc::clone(error)),
                _ => None,
            },
            Kind::Failed(error) => Some(Arc::clone(error)),
            Kind::File { .. } | Kind::Memory(_) => None,
        }
    }

    /// Waits until the first response arrived (or the resource failed or
    /// was cancelled), at most `timeout`. True when the resource is open.
    pub fn wait_open(&self, timeout: Duration) -> bool {
        let Kind::Net(inner) = &self.control.kind else {
            return self.error().is_none();
        };
        let deadline = Instant::now() + timeout;
        let mut st = inner.lock();
        while matches!(st.status, Status::Opening) && !st.cancelled {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            st = inner
                .reader_cv
                .wait_timeout(st, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        matches!(st.status, Status::Ready) && !st.cancelled
    }
}

impl std::fmt::Debug for MediaResource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MediaResource")
            .field("pos", &self.pos)
            .finish_non_exhaustive()
    }
}

/// Opens `request` for the media byte source.
pub(crate) fn open(
    mut request: Request,
    fetcher: &Arc<dyn Fetcher>,
    pool: &Arc<MediaPool>,
    budget: &Arc<ByteBudget>,
    options: MediaOptions,
) -> MediaResource {
    // The destination makes the request send `Accept-Encoding: identity`.
    if !matches!(request.destination, Destination::Video | Destination::Audio) {
        request.destination = Destination::Video;
    }
    // The jobs add their own range.
    request.headers.remove("range");
    match request.url.scheme() {
        "file" => open_file(&request.url),
        "data" => match crate::builtin::fetch(&request) {
            Some(Ok(response)) => MediaResource::from_bytes(response.body),
            Some(Err(error)) => MediaResource::failed(error),
            None => MediaResource::failed(NetError::Internal("data: URL not handled".into())),
        },
        "http" | "https" => MediaResource::network(
            request,
            Arc::clone(fetcher),
            Arc::clone(pool),
            Arc::clone(budget),
            options,
        ),
        scheme => MediaResource::failed(NetError::UnsupportedScheme(scheme.to_owned())),
    }
}

/// A `file:` URL: read directly (no cache and no read-ahead: the operating
/// system's cache does that). A missing file is status 404, as for images; a
/// directory or another kind of file is an error.
fn open_file(url: &Url) -> MediaResource {
    let Ok(path) = url.to_file_path() else {
        return MediaResource::failed(NetError::InvalidUrl {
            url: url.clone(),
            reason: "not a local file path".to_owned(),
        });
    };
    let opened = std::fs::metadata(&path).and_then(|metadata| {
        if metadata.is_file() {
            File::open(&path).map(|file| (file, metadata.len()))
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{} is not a regular file", path.display()),
            ))
        }
    });
    match opened {
        Ok((file, size)) => MediaResource::from_file(file, size),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            MediaResource::failed(NetError::Status(404))
        }
        Err(error) => MediaResource::failed(NetError::Io(error)),
    }
}
