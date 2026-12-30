//! The state of the `video` and `audio` elements (M14 features 6a and 6b,
//! ADR 0047 section 10; HTML "media elements",
//! <https://html.spec.whatwg.org/multipage/media.html>): one [`Element`]
//! per media element that has started to load or that a script used, in
//! [`Media`] (a field of the document's state).
//!
//! **The algorithms.** `select.rs` has the choice of a resource
//! ("resource selection algorithm": the `src` attribute, else the `source`
//! children whose `type` and `media` fit), `load.rs` the "media element
//! load algorithm" (`abort`, `emptied`, the reset of the state) and the
//! failures of a load, `step.rs` what the page's pump does with a fetch:
//! the notes of its pipeline become state changes and events,
//! `playback.rs` the playback API (`play()`, `pause()`, seeks, `volume`,
//! `muted`, autoplay, the end, the late failure).
//!
//! **Lockstep.** The state that scripts read changes only in `step` (and in
//! the calls of scripts), one unit for each element at a time: a unit changes
//! the state and queues its events, and the page delivers the events (each a
//! task) before the next unit. So the values that a listener reads
//! (`readyState`, `networkState`) are the same on every run, whatever the
//! speed of the threads. The reads of scripts first process the DOM changes
//! ([`crate::DocumentState`]'s `media_info`), so `v.src = x` shows in
//! `networkState` (`NETWORK_NO_SOURCE`) at once.
//!
//! **The stable state.** The part of the resource selection that HTML runs
//! "in a stable state" is a marker in the queue of tasks ([`Entry::Select`]):
//! the events that were queued before it are delivered in the state that
//! the synchronous part left, then `step` handles the marker (the step runs),
//! and the events that scripts queued after the marker (`play`,
//! `volumechange`) see the state that it made (`NETWORK_LOADING`), as in
//! Chromium. The step queues `loadstart` at the end.
//!
//! **Tasks** are queued as [`Entry::Task`] (a [`MediaTask`]: an event at a
//! node, or the settling of the `play()` promises of an element) and
//! delivered in order with `swb_web::ScriptRuntime::media_events`. They
//! follow Chromium's order (probes `media-states.json` and
//! `media-playback.json`): `loadstart`, `progress`, `suspend`,
//! `durationchange`, `resize`, `loadedmetadata`, then `loadeddata`,
//! `canplay`, `canplaythrough` together when the data is enough (Chromium
//! goes from `HAVE_METADATA` to `HAVE_ENOUGH_DATA` in one step), and
//! `error` (at the element, or at a `source`). `HAVE_CURRENT_DATA` and
//! `HAVE_FUTURE_DATA` show only after an underrun in real time, and
//! `HAVE_FUTURE_DATA` for a live stream (no duration) until its byte source
//! stops reading ahead (M16 step 3a, `Element::is_live`). A load
//! drops the tasks that are queued for its element (HTML "media element
//! load algorithm", step 6): each entry carries the epoch of its element,
//! which a load increases, and an entry of an older epoch is skipped at
//! delivery.
//!
//! **Fetches.** A load that starts (not under `preload=none`, until
//! `load()`, `play()` or an `autoplay` that is allowed) opens a pipeline
//! through [`Fetch`] (`backend.rs`); without the Cargo feature `media` it
//! fails with code 4 and no request. A pipeline that has been idle for 15 s
//! with all its data suspends (ADR 0047 section 6); an element that leaves
//! the document pauses (HTML) and suspends at once if it has all its data
//! (one that still loads goes on). `play()` and a seek open a suspended
//! pipeline again.

mod backend;
pub(crate) mod controls;
mod cues;
mod frames;
mod load;
mod playback;
mod retained;
mod select;
pub(crate) mod source;
mod step;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use swb_dom::{Document, NodeId};
use swb_net::Url;
use swb_web::{MediaDelivery, MediaErrorInfo, MediaInfo, MediaTask};

pub(crate) use backend::MediaContext;
use backend::{Failure, Fetch, Preload};
pub use backend::{MediaCounters, MediaSync};
pub(crate) use frames::VideoView;
pub(crate) use retained::RETAINED_FRAME_BUDGET;
pub(crate) use select::Cx;

/// `networkState` values (HTML "network states").
pub(crate) const NETWORK_EMPTY: u16 = 0;
pub(crate) const NETWORK_IDLE: u16 = 1;
pub(crate) const NETWORK_LOADING: u16 = 2;
pub(crate) const NETWORK_NO_SOURCE: u16 = 3;

/// `readyState` values (HTML "ready states").
pub(crate) const HAVE_NOTHING: u16 = 0;
pub(crate) const HAVE_METADATA: u16 = 1;
pub(crate) const HAVE_CURRENT_DATA: u16 = 2;
pub(crate) const HAVE_FUTURE_DATA: u16 = 3;
pub(crate) const HAVE_ENOUGH_DATA: u16 = 4;

/// An idle pipeline suspends after this many microseconds of page time (ADR
/// 0047 section 6: swb's choice). Due times are whole microseconds on both
/// sides of the page clock, so they compare without a margin.
pub(crate) const SUSPEND_AFTER_US: i64 = 15_000_000;

/// The most media elements that have a state. At the limit, the states of
/// elements outside the document that do not play go first; with none to
/// drop, a new element does not load (one warning).
pub(crate) const MAX_ELEMENTS: usize = 16_384;

/// The most tasks that one delivery hands over.
pub(crate) const MAX_DELIVERY: usize = 4096;

/// The most undelivered entries in the queue; a task that would come after
/// them is dropped (the settling of `play()` promises is not: it is one
/// entry for each run of promises). A page that makes more than this in one
/// task (a flood of `pause()` and `play()`) loses the events past the bound.
pub(crate) const MAX_QUEUED: usize = 65_536;

/// The most `play()` promises of one element that wait for their settling.
pub(crate) const MAX_PENDING_PLAYS: u64 = 65_536;

/// Page time in microseconds, the unit of the pipeline's clock, from page
/// time in milliseconds. It rounds: the time of a due point comes back from
/// `Pipeline::next_due` in microseconds, goes through the page clock as
/// milliseconds, and must give the same microsecond again (truncating gave
/// one too few, and virtual time jumped to a point that was not yet due, again
/// and again).
pub(crate) fn ms_to_us(ms: f64) -> i64 {
    (ms * 1000.0).round() as i64
}

/// The `preload` attribute of an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreloadAttr {
    None,
    Metadata,
    Auto,
}

impl PreloadAttr {
    /// How much a fetch reads ahead (`none` only after a load that was
    /// asked for).
    pub(crate) fn read_ahead(self) -> Preload {
        match self {
            PreloadAttr::Auto => Preload::Auto,
            PreloadAttr::None | PreloadAttr::Metadata => Preload::Metadata,
        }
    }
}

/// Where an element is in the load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Nothing runs: `NETWORK_EMPTY`.
    Empty,
    /// The load algorithm ran; the part of the resource selection that HTML
    /// runs in a stable state waits for its marker in the queue.
    Selecting,
    /// A resource was chosen and `preload=none` defers its fetch.
    Deferred,
    /// A fetch runs, or ended with the data that it has.
    Fetching,
    /// The `source` children are used up: waits for a new one.
    Waiting,
    /// The `src` attribute failed.
    Failed,
    /// A `MediaSource` is attached (M15 step 3a, `source.rs`); after its
    /// metadata the element's fetch is the pipeline of its packet feed
    /// (step 3b1).
    Source,
}

/// An entry of the queue of media element tasks.
#[derive(Clone, Copy)]
pub(super) enum Entry {
    /// A task for the node `target` of the media element `owner`, queued
    /// in the epoch of the element.
    Task {
        target: NodeId,
        owner: NodeId,
        epoch: u32,
        task: MediaTask,
    },
    /// The stable-state step of the resource selection of `node` waits here
    /// (see the module comment).
    Select { node: NodeId, epoch: u32 },
    /// Work of Media Source Extensions that runs as a task of its own (an
    /// append, a removal, the metadata; `source.rs`).
    Mse(source::MseOp),
}

/// The playback that runs without a pipeline after a late failure (see
/// `playback.rs`): the pipeline is gone, so the element counts the time
/// itself until the damage. All times are whole microseconds.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Emulation {
    /// The media time and the page time where it started.
    pub(crate) anchor_media: i64,
    pub(crate) anchor: i64,
    /// The media time of the next `timeupdate` and of the damage.
    pub(crate) next_tick: i64,
    pub(crate) deadline: i64,
}

impl Emulation {
    /// The media time at page time `now`.
    pub(crate) fn position(&self, now: i64) -> i64 {
        self.anchor_media
            .saturating_add(now.saturating_sub(self.anchor))
            .min(self.deadline)
    }

    /// The page time of the next unit of work.
    pub(crate) fn next_due(&self) -> i64 {
        self.anchor.saturating_add(
            self.next_tick
                .min(self.deadline)
                .saturating_sub(self.anchor_media),
        )
    }
}

/// What an element knows of its load and its playback.
pub(crate) struct Element {
    /// A `video` element (else `audio`).
    pub(crate) video: bool,
    pub(crate) phase: Phase,
    pub(crate) network_state: u16,
    pub(crate) ready_state: u16,
    /// `currentSrc`.
    pub(crate) current_src: String,
    pub(crate) error: Option<MediaErrorInfo>,
    pub(crate) meta: Option<backend::Meta>,
    /// The load was asked for by `load()` (or a later `play()`): it does not
    /// wait for the user under `preload=none`.
    pub(crate) forced: bool,
    /// Children mode: the pointer of the selection in the children (after
    /// the last `source` that it took); `None` before children mode.
    pub(crate) pointer: Option<select::Pointer>,
    /// The `source` whose resource is fetched (`None` in attribute mode).
    pub(crate) candidate: Option<NodeId>,
    /// The resource that `preload=none` keeps back.
    pub(crate) deferred: Option<Url>,
    pub(crate) fetch: Option<Fetch>,
    /// `progress` was queued for this fetch.
    pub(crate) progress_sent: bool,
    /// `suspend` was queued for this fetch (the network is idle).
    pub(crate) suspend_sent: bool,
    /// The page time (microseconds) since which the element has been idle
    /// with all its data, for the suspend of its pipeline.
    pub(crate) idle_since: Option<i64>,
    /// The epoch of the element: a load increases it, and the queued tasks
    /// of older epochs are dropped.
    pub(crate) epoch: u32,
    /// A seek ended or playback started since the last load: the cues of
    /// the text tracks are live (M15 step 4b, `cues.rs`).
    pub(crate) cues_started: bool,
    // ----- Playback (feature 6b) -----
    /// `paused`.
    pub(crate) paused: bool,
    /// HTML "can autoplay flag": cleared by `play()` and `pause()`.
    pub(crate) can_autoplay: bool,
    /// `seeking`.
    pub(crate) seeking: bool,
    /// Playback reached the end (`ended`, with `loop` off).
    pub(crate) ended: bool,
    /// A looping media reached its end: the next unit seeks to the start.
    pub(crate) loop_pending: bool,
    /// The first data of an `autoplay` element that the policy allows as a
    /// muted `video` came: the next unit starts it.
    pub(crate) autoplay_pending: bool,
    /// The source failed (no metadata): the next unit queues `error` and
    /// ends the playback that was asked for.
    pub(crate) failed_pending: bool,
    /// The first data of the load was reported.
    pub(crate) first_data: bool,
    /// Where playback starts when the metadata arrives: a `currentTime` that
    /// a script set before it (HTML "default playback start position").
    pub(crate) default_start: Option<f64>,
    /// `volume`, `muted`, `playbackRate`, `defaultPlaybackRate`: they stay
    /// when the element loads again.
    pub(crate) volume: f64,
    pub(crate) muted: bool,
    pub(crate) rate: f64,
    pub(crate) default_rate: f64,
    /// The element plays because the policy lets a muted `video` play
    /// without an activation: it pauses when a script unmutes it before the
    /// user has done anything (Chromium).
    pub(crate) muted_exempt: bool,
    /// `played`: the ranges that playback covered (sorted, not touching).
    pub(crate) played: Vec<(f64, f64)>,
    /// Where the current run of playback began (`played` takes it at the
    /// next stop).
    pub(crate) run_start: Option<f64>,
    /// The numbers of the `play()` promises: the last one made, the highest
    /// one that waits for the next `playing` (or a rejection), and the
    /// highest one whose settling was delivered.
    pub(crate) play_last: u64,
    pub(crate) pending_upto: Option<u64>,
    pub(crate) play_delivered: u64,
    /// The failure that came after the metadata (see `playback.rs`), and the
    /// playback that counts the time until it comes out.
    pub(crate) damage: Option<Failure>,
    pub(crate) emulation: Option<Emulation>,
    /// The position of an element whose pipeline failed.
    pub(crate) frozen: Option<f64>,
    /// HTML "show poster flag": set at each load, cleared by `play()` and by
    /// a seek after the metadata. While it is set a video with a `poster`
    /// attribute shows its poster, else its frame (ADR 0047 section 9).
    pub(crate) show_poster: bool,
    /// The element has a box (`false`: `display: none`, or not in the
    /// document): its frames are not converted (ADR 0047 section 6).
    pub(crate) painted: bool,
    /// The element has a painted box anywhere (in the GUI also outside the
    /// window of the videos); for the budget of retained frames (M14
    /// feature 10a, `retained.rs`).
    pub(crate) has_box: bool,
    /// The size of that box in device pixels (the bounds of its border box
    /// with the document's transforms), when its image is drawn no larger
    /// than the box (`object-fit` other than `none`): a retained frame may
    /// then be kept at that size (`retained.rs`).
    pub(crate) box_size: Option<(f32, f32)>,
    /// The last update of the painted flags at which the element was
    /// painted ([`Media::paint_tick`]).
    pub(crate) painted_at: u64,
    /// A script read a frame of the element (a texture upload, `drawImage`;
    /// ADR 0181): it counts as painted from then on, with or without a box,
    /// so that its frames are converted.
    pub(crate) read_by_script: bool,
    // ----- The default controls (feature 9) -----
    /// The state of the pointer and the auto-hide of the default controls.
    pub(crate) controls: controls::Controls,
    // ----- Media Source Extensions (M15 step 3a) -----
    /// The attached `MediaSource` (`source.rs`).
    pub(crate) source: Option<swb_web::MseId>,
    /// The natural size from the initialization segment, after the
    /// metadata.
    pub(crate) mse_size: Option<(u32, u32)>,
    /// The metadata marker is queued.
    pub(crate) mse_metadata_queued: bool,
    /// The page time (microseconds) of the last `progress` after an append.
    pub(crate) mse_progress_at: Option<i64>,
    /// The element's `buffered` at that `progress` (seconds).
    pub(crate) mse_buffered_seen: Vec<(f64, f64)>,
    /// A `progress` after an append waits for the data at the position
    /// (M15 step 3b1): Chromium fires it after `canplay` and
    /// `canplaythrough` when the append brought the data that playback
    /// waited for (row `mux-append-order`).
    pub(crate) mse_progress_held: bool,
    // ----- The network watch (M16 step 2b) -----
    /// What the element knows of the data that the network delivers, for
    /// `stalled`.
    pub(crate) net: NetWatch,
}

/// The `stalled` event comes this long (microseconds of page time) after the
/// last data of the network. HTML says 3 s ("the user agent is trying to
/// fetch media data but data is unexpectedly not forthcoming"); Chromium 148
/// measured 3.232 to 3.246 s in every case (3.2 s after the last `progress`
/// of the pause cases, 3.23 s after `loadstart` for a server that sends no
/// byte; ADR 0047 "Implementation notes (M16 step 2b)").
pub(crate) const STALLED_AFTER_DATA_US: i64 = 3_240_000;

/// ... and at least this long after `waiting` (the media time reached the
/// end of the data): Chromium fires it 1.11 to 1.17 s after `waiting`. Its
/// last read of the stream lies about 2.1 s before the position reaches the
/// end of the data (it reads about 2.3 s ahead), so 3.24 s after that read is
/// 1.1 s after `waiting`; swb reads at the end of the data later than that,
/// so the lower bound reproduces the time.
pub(crate) const STALLED_AFTER_WAIT_US: i64 = 1_140_000;

/// What an element knows of the network for `stalled` (M16 step 2b).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct NetWatch {
    /// The bytes that the network delivered, at the last look (the count
    /// moves with each network read, not by whole blocks).
    pub(crate) received: u64,
    /// The page time (microseconds) of the last look that saw the count
    /// change, or of the start of the load.
    pub(crate) data_us: i64,
    /// The page time since which the element waits for data: the start of
    /// the load until its first data, and each `waiting` of an underrun
    /// until playback goes on.
    pub(crate) wait_us: Option<i64>,
    /// `stalled` was queued and no data has come since.
    pub(crate) stalled: bool,
}

impl Element {
    /// The page time (microseconds) at which `stalled` is due, if it can
    /// fire: the element waits for data, no `stalled` is out, and the byte
    /// source's reader waits for the network. It is the later of
    /// [`STALLED_AFTER_DATA_US`] after the last data and
    /// [`STALLED_AFTER_WAIT_US`] after the start of the wait.
    pub(crate) fn stalled_due(&self) -> Option<i64> {
        let wait = self.net.wait_us?;
        if self.net.stalled || self.phase != Phase::Fetching {
            return None;
        }
        let fetch = self.fetch.as_ref()?;
        if fetch.is_suspended() || !fetch.input_waiting() {
            return None;
        }
        Some(
            self.net
                .data_us
                .saturating_add(STALLED_AFTER_DATA_US)
                .max(wait.saturating_add(STALLED_AFTER_WAIT_US)),
        )
    }
}

impl Element {
    fn new(video: bool, muted: bool) -> Element {
        Element {
            video,
            phase: Phase::Empty,
            network_state: NETWORK_EMPTY,
            ready_state: HAVE_NOTHING,
            current_src: String::new(),
            error: None,
            meta: None,
            forced: false,
            pointer: None,
            candidate: None,
            deferred: None,
            fetch: None,
            progress_sent: false,
            suspend_sent: false,
            idle_since: None,
            epoch: 0,
            cues_started: false,
            paused: true,
            can_autoplay: true,
            seeking: false,
            ended: false,
            loop_pending: false,
            autoplay_pending: false,
            failed_pending: false,
            first_data: false,
            default_start: None,
            volume: 1.0,
            muted,
            rate: 1.0,
            default_rate: 1.0,
            muted_exempt: false,
            played: Vec::new(),
            run_start: None,
            play_last: 0,
            pending_upto: None,
            play_delivered: 0,
            damage: None,
            emulation: None,
            frozen: None,
            show_poster: true,
            painted: true,
            read_by_script: false,
            has_box: true,
            box_size: None,
            painted_at: 0,
            controls: controls::Controls::default(),
            source: None,
            mse_size: None,
            mse_metadata_queued: false,
            mse_progress_at: None,
            mse_buffered_seen: Vec::new(),
            mse_progress_held: false,
            net: NetWatch::default(),
        }
    }

    /// The playback position (seconds) at page time `now_ms`: the number
    /// that `currentTime` reads. Before the metadata it is the position that
    /// a script set, or 0.
    pub(crate) fn position(&self, now_ms: f64) -> f64 {
        if let Some(emulation) = &self.emulation {
            return swb_media::mse::us_to_seconds(emulation.position(ms_to_us(now_ms)));
        }
        if let Some(frozen) = self.frozen {
            return frozen;
        }
        match (&self.fetch, &self.meta) {
            (Some(fetch), Some(_)) => fetch.position_at(ms_to_us(now_ms)),
            _ => self.default_start.unwrap_or(0.0),
        }
    }

    /// A live stream (M16 step 3a): a resource with no duration (`duration`
    /// is `Infinity`) whose byte source cannot seek and has no size, that no
    /// `MediaSource` feeds (the byte source's window reads such a resource
    /// only a window ahead: `swb_net` `State::is_live_stream`; a resource
    /// with a size reads ahead as for a file, and the element follows it).
    /// After the end by close its duration is known and it is a file that
    /// cannot seek. Chromium: `readyState` is 3 (`HAVE_FUTURE_DATA`) until
    /// the loader stops (the window of the byte source is full: 4,
    /// `suspend`, `canplaythrough`), `seekable` is `[0, Infinity)`, and
    /// `buffered` is empty before the first data.
    pub(crate) fn is_live(&self) -> bool {
        self.meta.as_ref().is_some_and(|m| self.is_live_with(m))
    }

    /// [`Element::is_live`] for the metadata `meta` (which the element does
    /// not hold yet when the metadata arrives): the one definition.
    pub(crate) fn is_live_with(&self, meta: &backend::Meta) -> bool {
        self.source.is_none()
            && meta.duration.is_infinite()
            && !meta.seekable
            && !self.fetch.as_ref().is_some_and(Fetch::has_size)
    }

    /// A seek of a live stream past its `buffered` waits for data that no
    /// request brings (Chromium: `seeking` for good, until the next seek):
    /// it is no work that virtual time waits for.
    pub(crate) fn waits_past_buffered(&self) -> bool {
        self.seeking && self.frozen.is_some() && self.is_live()
    }

    /// The `readyState` at which the page need not wait for the load (virtual
    /// time): 4, and for a live stream 3 (its 4 comes when the byte source
    /// stops reading ahead, which a slow stream never does).
    pub(crate) fn enough_state(&self) -> u16 {
        if self.is_live() {
            HAVE_FUTURE_DATA
        } else {
            HAVE_ENOUGH_DATA
        }
    }

    /// `buffered` of an element that plays from the network: the ranges of
    /// its byte source. Before the first data a live stream has no range
    /// (Chromium: `buffered` is empty at `loadedmetadata`).
    fn net_buffered(&self) -> Vec<(f64, f64)> {
        match (&self.fetch, &self.meta) {
            (Some(_), Some(_)) if self.is_live() && !self.first_data => Vec::new(),
            (Some(fetch), Some(m)) => fetch.buffered(m.duration),
            _ => Vec::new(),
        }
    }

    /// The silent state that the autoplay policy accepts for a `video`:
    /// muted, or a volume of 0.
    pub(crate) fn silent(&self) -> bool {
        self.muted || self.volume == 0.0
    }

    /// `played` as it reads now: the ranges that playback covered, and the
    /// run that goes on.
    fn played_now(&self, now_ms: f64) -> Vec<(f64, f64)> {
        let mut ranges = self.played.clone();
        if let Some(start) = self.run_start {
            playback::add_range(&mut ranges, start, self.position(now_ms).max(start));
        }
        ranges
    }

    /// What the element reports to scripts at page time `now_ms`.
    fn info(&self, now_ms: f64) -> MediaInfo {
        let meta = self.meta.as_ref();
        let live = self.is_live();
        let buffered = self.net_buffered();
        let seekable = match meta {
            Some(m) if m.seekable => vec![(0.0, m.duration)],
            // A live stream seeks in the data that it delivered: the
            // range is the whole timeline while the stream runs, from where
            // its byte source's cache starts (0 until the cache evicted its
            // oldest bytes: M16 step 3b1; HTML "seekable": the ranges that
            // the user agent can seek to; Chromium's cap is not measured).
            Some(_) if live => vec![(
                self.fetch.as_ref().map_or(0.0, Fetch::stream_start),
                f64::INFINITY,
            )],
            Some(_) => vec![(0.0, 0.0)],
            None => Vec::new(),
        };
        let size = meta.and_then(|m| m.size).filter(|_| self.video);
        MediaInfo {
            network_state: self.network_state,
            ready_state: self.ready_state,
            current_src: self.current_src.clone(),
            error: self.error.clone(),
            duration: meta.map_or(f64::NAN, |m| m.duration),
            current_time: self.position(now_ms),
            paused: self.paused,
            seeking: self.seeking,
            video_width: size.map_or(0, |s| s.0),
            video_height: size.map_or(0, |s| s.1),
            buffered,
            seekable,
            played: self.played_now(now_ms),
            ended: self.ended,
            volume: self.volume,
            muted: self.muted,
            playback_rate: self.rate,
            default_playback_rate: self.default_rate,
        }
    }

    /// Whether virtual time must wait for this element: a selection step, a
    /// fetch that opens or has notes that the page has not handled, data
    /// that is not enough yet.
    fn pending(&self) -> bool {
        if self.failed_pending {
            return true;
        }
        match self.phase {
            Phase::Selecting => true,
            Phase::Fetching => {
                let Some(fetch) = &self.fetch else {
                    return false;
                };
                if fetch.is_suspended() {
                    return false;
                }
                // A reader that waited for the network for the pipeline's
                // limit (`input_starved`) leaves nothing that the page waits
                // for: virtual time goes on, to `stalled` and the timers of
                // the page (M16 step 2b).
                let starved = fetch.input_starved();
                let pending = self.loop_pending
                    || self.autoplay_pending
                    || fetch.has_notes()
                    || fetch.pending()
                    || (self.meta.is_some()
                        && self.ready_state < self.enough_state()
                        && self.damage.is_none()
                        && !self.waits_past_buffered()
                        && !starved)
                    || (self.meta.is_some()
                        && !self.suspend_sent
                        && !fetch.net_idle()
                        && !starved
                        && !fetch.net_quiet());
                // The owner that waits for the byte source (the metadata,
                // `suspend`) has the pipeline wake it after the limit. After
                // `fetch.pending()`, which withdraws the need of a pipeline
                // without pending work (M16 step 2b).
                if fetch.net_held(self.meta.is_some(), self.suspend_sent) {
                    fetch.await_net();
                }
                pending
            }
            // A `MediaSource`'s pipeline: its decoding is pending work, its
            // waits for the page's appends are not (ADR 0048 section 6).
            Phase::Source => self.fetch.as_ref().is_some_and(|fetch| {
                !fetch.is_suspended()
                    && (self.loop_pending
                        || self.autoplay_pending
                        || fetch.has_notes()
                        || fetch.pending()
                        || self.mse_progress_held)
            }),
            Phase::Empty | Phase::Deferred | Phase::Waiting | Phase::Failed => false,
        }
    }

    /// The page time (ms) of the next unit of work that time brings: the
    /// next frame, `timeupdate` point or end of the pipeline, the next tick
    /// or the damage of a playback without a pipeline, the suspend of an
    /// idle pipeline.
    fn next_due(&self, coarse: bool, now_us: i64) -> Option<f64> {
        let idle = self
            .idle_since
            .map(|since| since.saturating_add(SUSPEND_AFTER_US) as f64 / 1000.0);
        let pipeline = self.fetch.as_ref().and_then(|f| f.next_due(coarse, now_us));
        let emulation = self
            .emulation
            .as_ref()
            .map(|e| e.next_due() as f64 / 1000.0);
        let stalled = self.stalled_due().map(|t| t as f64 / 1000.0);
        [idle, pipeline, emulation, stalled]
            .into_iter()
            .flatten()
            .reduce(f64::min)
    }
}

/// The media elements of a document.
pub(crate) struct Media {
    /// The page's shared state (the bound on open pipelines).
    pub(super) ctx: MediaContext,
    /// By node: the iteration order, and so the order of the events of
    /// different elements, is the same on every run.
    pub(super) elements: BTreeMap<NodeId, Element>,
    /// The tasks that wait for the script runtime, in order.
    pub(super) events: VecDeque<Entry>,
    /// The elements whose next unit is the one after a failed source
    /// (`Element::failed_pending`), in node order; an entry of an element
    /// that a load reset does nothing. A set, so that a page with 16,000
    /// failing videos does not search all elements at each step.
    pub(super) failed: BTreeSet<NodeId>,
    /// The number of the last `MediaError` that an element got.
    pub(super) error_serial: u64,
    /// The page time of the last step, in microseconds.
    pub(super) now_us: i64,
    pub(super) warned: bool,
    /// The elements whose images (the natural size, the frame, whether the
    /// poster shows) may have changed since the document last took them
    /// ([`Media::take_touched`]): the node of each unit of a step and of each
    /// call of a script. A document with thousands of media elements does not
    /// look at all of them after each unit.
    pub(super) touched: BTreeSet<NodeId>,
    /// The states of elements went (the table purged, the document left):
    /// the next sync looks at all of them.
    pub(super) resync_all: bool,
    /// The pointer's side of the default controls (feature 9).
    pub(crate) ui: controls::PointerState,
    /// The frames that elements keep while their pipelines hold no place,
    /// and their budget (M14 feature 10a, `retained.rs`).
    pub(crate) retained: retained::Retained,
    /// The number of updates of the painted flags (`Element::painted_at`).
    pub(super) paint_tick: u64,
    /// A script made a canvas or a WebGL context. A video without a box is then a
    /// likely source of its drawings or textures and converts its frames, so that
    /// the first read has one, also while the video plays (as in Chromium).
    pub(crate) canvas_made: bool,
    /// The time that the reads of scripts waited for frames
    /// ([`Media::script_frame`]).
    pub(super) script_waits: frames::ScriptWaits,
    /// The `MediaSource` and `SourceBuffer` records (`source.rs`).
    pub(super) sources: source::Sources,
    /// What the bindings told the engine about the cues of the text tracks
    /// of a media element (M15 step 4b, `cues.rs`); an element has an entry
    /// while a track is enabled.
    pub(super) cue_watch: HashMap<NodeId, cues::CueWatch>,
}

impl Media {
    /// True if the page is hidden ([`crate::Page::set_window_hidden`]).
    pub(crate) fn window_hidden(&self) -> bool {
        self.ctx.window_hidden()
    }

    /// No elements.
    pub(crate) fn new(ctx: MediaContext) -> Media {
        Media {
            ctx,
            elements: BTreeMap::new(),
            events: VecDeque::new(),
            failed: BTreeSet::new(),
            error_serial: 0,
            now_us: 0,
            warned: false,
            touched: BTreeSet::new(),
            resync_all: false,
            ui: controls::PointerState::default(),
            retained: retained::Retained::default(),
            paint_tick: 0,
            canvas_made: false,
            script_waits: frames::ScriptWaits::default(),
            sources: source::Sources::default(),
            cue_watch: HashMap::new(),
        }
    }

    /// Adds the elements that play, load or have an event to come: they go on also outside
    /// the document (HTML "Playing the media resource": an element that may still play is
    /// not garbage).
    pub(crate) fn add_busy(&self, nodes: &mut HashSet<NodeId>) {
        for (&node, element) in &self.elements {
            let loads = match element.phase {
                Phase::Selecting | Phase::Source => true,
                Phase::Fetching => !element.suspend_sent || element.pending(),
                Phase::Empty | Phase::Deferred | Phase::Waiting | Phase::Failed => {
                    element.failed_pending
                }
            };
            if loads || !element.paused || element.seeking {
                nodes.insert(node);
            }
        }
        for entry in &self.events {
            match entry {
                Entry::Task { target, owner, .. } => nodes.extend([*target, *owner]),
                Entry::Select { node, .. } => {
                    nodes.insert(*node);
                }
                // It names a `MediaSource`; its element is in the phase `Source`.
                Entry::Mse(_) => {}
            }
        }
    }

    /// Forgets the elements that left the arena `dom`: their pipelines close.
    pub(crate) fn drop_gone(&mut self, dom: &Document) {
        let before = self.elements.len();
        self.elements.retain(|node, _| dom.has(*node));
        self.failed.retain(|node| dom.has(*node));
        self.touched.retain(|node| dom.has(*node));
        self.cue_watch.retain(|node, _| dom.has(*node));
        self.resync_all |= self.elements.len() != before;
    }

    /// Forgets every element: the pipelines close (a document that left its
    /// frame).
    pub(crate) fn clear(&mut self) {
        self.elements.clear();
        self.cue_watch.clear();
        self.sources = source::Sources::default();
        self.events.clear();
        self.retained.clear();
        self.resync_all = true;
        self.ui = controls::PointerState::default();
    }

    /// Notes that the images of the element `node` may have changed.
    pub(crate) fn touch(&mut self, node: NodeId) {
        self.touched.insert(node);
    }

    /// The elements noted by [`Media::touch`] since the last call.
    pub(crate) fn take_touched(&mut self) -> Vec<NodeId> {
        std::mem::take(&mut self.touched).into_iter().collect()
    }

    /// Whether the document has to look at all elements ([`Media::resync_all`]);
    /// clears the flag.
    pub(crate) fn take_resync_all(&mut self) -> bool {
        std::mem::take(&mut self.resync_all)
    }

    /// True if no media element has a state.
    pub(crate) fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }

    /// The number of entries that wait for delivery.
    pub(crate) fn event_count(&self) -> usize {
        self.events.len()
    }

    /// True if tasks wait for delivery (the next entry is a task, not the
    /// marker of a step: [`Media::step`] handles that).
    pub(crate) fn has_events(&self) -> bool {
        matches!(self.events.front(), Some(Entry::Task { .. }))
    }

    /// The page time of the media state, in milliseconds.
    pub(crate) fn now_ms(&self) -> f64 {
        self.now_us as f64 / 1000.0
    }

    /// Takes the next tasks for the script runtime (at most
    /// [`MAX_DELIVERY`]), up to the next stable-state marker, which stays at
    /// the front: the page runs [`Media::step`], which handles it, before
    /// it asks again. Tasks of an older epoch of their element are dropped.
    pub(crate) fn take_events(&mut self) -> Vec<MediaDelivery> {
        let mut out = Vec::new();
        while out.len() < MAX_DELIVERY {
            // A marker that a later load replaced does nothing: it goes
            // here, or a flood of loads would cost a round for each.
            if let Some(&Entry::Select { node, epoch }) = self.events.front()
                && !self
                    .elements
                    .get(&node)
                    .is_some_and(|e| e.epoch == epoch && e.phase == Phase::Selecting)
            {
                self.events.pop_front();
                continue;
            }
            let Some(&Entry::Task {
                target,
                owner,
                epoch,
                task,
            }) = self.events.front()
            else {
                break;
            };
            self.events.pop_front();
            // `task_begin` drops a task of an older epoch at its delivery
            // too, so this check changes no result; it only saves the
            // budget of `MAX_DELIVERY` and the round trip for tasks that a
            // load dropped (a flood of loads queues many). A load does not
            // drop the events of Media Source Extensions.
            if !matches!(
                task,
                MediaTask::Mse(..) | MediaTask::SyncTracks | MediaTask::Cues(_)
            ) && self.elements.get(&owner).is_some_and(|e| e.epoch != epoch)
            {
                continue;
            }
            out.push(MediaDelivery {
                target,
                owner,
                epoch,
                task,
            });
        }
        out
    }

    /// A task is about to run ([`swb_web::EngineHost::media_task_begin`]):
    /// false if a load of its element dropped it since it was handed over.
    /// A settling of promises counts as delivered.
    pub(crate) fn task_begin(&mut self, owner: NodeId, epoch: u32, task: MediaTask) -> bool {
        if matches!(
            task,
            MediaTask::Mse(..) | MediaTask::SyncTracks | MediaTask::Cues(_)
        ) {
            return true;
        }
        let Some(element) = self.elements.get_mut(&owner) else {
            return true;
        };
        if element.epoch != epoch {
            return false;
        }
        if let MediaTask::ResolvePlay(upto) | MediaTask::RejectPlay(upto, _) = task {
            element.play_delivered = element.play_delivered.max(upto);
        }
        true
    }

    /// The `track` children of the media element `node` changed: queues the
    /// task that brings its list of text tracks up to date (M15 step 4a).
    pub(crate) fn sync_tracks(&mut self, node: NodeId) {
        self.push_task(node, node, MediaTask::SyncTracks);
    }

    /// Queues the event `name` at `node`, a media element.
    pub(super) fn queue(&mut self, node: NodeId, name: &'static str) {
        self.queue_for(node, node, name);
    }

    /// Queues the event `name` at `target` (a media element or one of its
    /// `source` children) for the media element `owner`.
    pub(super) fn queue_for(&mut self, owner: NodeId, target: NodeId, name: &'static str) {
        self.push_task(owner, target, MediaTask::Event(name));
    }

    /// Queues a task for the media element `owner`. A settling of promises
    /// joins the one before it when that is the last entry (a flood of
    /// `play()` calls makes one entry); a bound on the queue drops the
    /// events past it.
    pub(super) fn push_task(&mut self, owner: NodeId, target: NodeId, task: MediaTask) {
        let epoch = self.elements.get(&owner).map_or(0, |e| e.epoch);
        if let Some(Entry::Task {
            target: last_target,
            owner: last_owner,
            epoch: last_epoch,
            task: last_task,
        }) = self.events.back_mut()
            && *last_owner == owner
            && *last_target == target
            && *last_epoch == epoch
        {
            match (&*last_task, task) {
                (MediaTask::ResolvePlay(_), MediaTask::ResolvePlay(upto)) => {
                    *last_task = MediaTask::ResolvePlay(upto);
                    return;
                }
                (MediaTask::RejectPlay(_, a), MediaTask::RejectPlay(upto, b)) if *a == b => {
                    *last_task = MediaTask::RejectPlay(upto, b);
                    return;
                }
                _ => {}
            }
        }
        let settles = !matches!(task, MediaTask::Event(_));
        if self.events.len() >= MAX_QUEUED && !settles {
            return;
        }
        self.events.push_back(Entry::Task {
            target,
            owner,
            epoch,
            task,
        });
    }

    /// Queues the stable-state step of the resource selection of `node`.
    pub(super) fn queue_select(&mut self, node: NodeId) {
        let epoch = self.elements.get(&node).map_or(0, |e| e.epoch);
        self.events.push_back(Entry::Select { node, epoch });
    }

    /// What `node` reports to scripts: its state, or the default of an
    /// element that has none (`muted_attribute`: the `muted` content
    /// attribute that it was made with).
    pub(crate) fn info(&self, node: NodeId, muted_attribute: bool) -> MediaInfo {
        self.elements.get(&node).map_or_else(
            || MediaInfo {
                muted: muted_attribute,
                ..MediaInfo::default()
            },
            |element| {
                let mut info = element.info(self.now_ms());
                if let Some(id) = element.source {
                    self.mse_fill_info(id, element, &mut info);
                }
                info
            },
        )
    }

    /// `currentTime` of `node` (a cheap read, ADR 0048 section 4).
    pub(crate) fn current_time(&self, node: NodeId) -> f64 {
        self.elements
            .get(&node)
            .map_or(0.0, |e| e.position(self.now_ms()))
    }

    /// `paused` of `node` (a cheap read).
    pub(crate) fn paused(&self, node: NodeId) -> bool {
        self.elements.get(&node).is_none_or(|e| e.paused)
    }

    /// `buffered` of `node` (a cheap read): no other member is built.
    pub(crate) fn buffered(&self, node: NodeId) -> Vec<(f64, f64)> {
        let Some(element) = self.elements.get(&node) else {
            return Vec::new();
        };
        if let Some(id) = element.source {
            return self.mse_element_buffered(id);
        }
        element.net_buffered()
    }

    /// Whether virtual time must wait for a media element.
    pub(crate) fn pending(&self) -> bool {
        self.elements.values().any(Element::pending) || self.mse_pending()
    }

    /// Whether the pipeline of a `MediaSource` has pending work (it decodes
    /// what an append brought), or a marker of Media Source Extensions
    /// waits. In virtual time the page takes no network completion
    /// meanwhile: the events of the data (`loadeddata`, `canplay`, the end
    /// of a seek) then come before the page's next fetch completes, on every
    /// run, as in Chromium when its fetches take longer than the decode.
    pub(crate) fn source_pending(&self) -> bool {
        self.elements
            .values()
            .any(|e| e.phase == Phase::Source && e.pending())
            || self.mse_pending()
    }

    /// The page time (ms) of the next media due time: a frame or
    /// `timeupdate` point of a playing pipeline, the damage of a playback
    /// that counts its own time, the suspend of an idle pipeline. With
    /// `coarse` (a real-time page), a video that is not painted has no frame
    /// times (`Pipeline::next_wake`). `now_us` is the page time now: an
    /// element on the audio clock converts its due time to page time with it
    /// (ADR 0047 notes of feature 8).
    pub(crate) fn next_due(&self, coarse: bool, now_us: i64) -> Option<f64> {
        self.elements
            .values()
            .filter_map(|e| e.next_due(coarse, now_us))
            .chain(self.reduce_due(now_us))
            .chain(self.cue_due(coarse, now_us))
            .reduce(f64::min)
    }

    /// The number of elements with a pipeline that runs: not suspended, not
    /// failed, not waiting for a place.
    pub(crate) fn open_fetches(&self) -> usize {
        self.elements
            .values()
            .filter(|e| e.fetch.as_ref().is_some_and(Fetch::can_suspend))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::Emulation;

    /// The emulated playback after a late failure counts from its anchor and
    /// stops at the place of the failure; its next unit is the next
    /// `timeupdate` or the failure, whichever comes first.
    #[test]
    fn the_emulation_stops_at_the_failure() {
        let e = Emulation {
            anchor_media: 500_000,
            anchor: 10_000_000,
            next_tick: 750_000,
            deadline: 900_000,
        };
        assert_eq!(e.position(10_000_000), 500_000);
        assert_eq!(e.position(10_300_000), 800_000);
        assert_eq!(e.position(10_400_000), 900_000);
        assert_eq!(e.position(99_000_000), 900_000);
        assert_eq!(e.next_due(), 10_250_000);
        let late = Emulation {
            next_tick: 1_000_000,
            ..e
        };
        assert_eq!(late.next_due(), 10_400_000);
        let far = Emulation {
            anchor: i64::MAX - 10,
            next_tick: i64::MAX,
            deadline: i64::MAX,
            ..e
        };
        // Far times saturate and do not overflow.
        assert_eq!(far.position(i64::MAX), 500_010);
        assert_eq!(far.next_due(), i64::MAX);
    }
}
