//! With the feature: a pipeline over the loader's media byte source.

use std::collections::VecDeque;

use swb_media::mse::{FeedHandle, us_to_seconds};
use swb_media::output::{Phase, Source, lead_frames};
use swb_media::pipeline::{AudioOutput, Pipeline, PipelineOptions, Report, SourceOpener};
use swb_media::{ClockSource, FeedSource, MediaError};
use swb_net::{MediaHandle, MediaOptions, ReadAhead};

use super::{
    FORMAT_ERROR, Failure, Loader, MediaContext, MediaCounters, Meta, Note, Preload, Request,
    duration_us,
};

/// The metadata waits until the byte source has read this much (or all
/// of a smaller resource): a small file is read whole before the first
/// event, so the events do not depend on how fast the threads are.
const SETTLE_BYTES: usize = 1 << 20;

/// Ranges of an audio file's `buffered` (bytes by the file's rate, and
/// what the demuxer read) that are this close are one range.
const JOIN_GAP_S: f64 = 0.1;

/// A pipeline and the byte source under it (none for the packet feed
/// of a `MediaSource`).
pub(crate) struct Fetch {
    pipeline: Pipeline,
    handle: Option<MediaHandle>,
    video: bool,
    /// The URL of the request and whether it is a CORS request (the
    /// `crossorigin` attribute); `None` for the packet feed of a
    /// `MediaSource`. For [`Fetch::origin_clean`].
    request: Option<(swb_net::Url, bool)>,
    /// Reports that `poll` took and the element has not read.
    notes: VecDeque<Note>,
    /// The metadata was reported.
    metadata_seen: bool,
    /// The first data was reported (or made up after a late failure).
    first_data: bool,
    /// A seek came while the note of the first data waited: the note
    /// follows the end of the seek (see [`Fetch::seek`]).
    first_data_held: bool,
    /// A failure that came after the metadata: the element keeps it for
    /// the playback (feature 6b) and does not report it at load, as
    /// Chromium loads a file whose damage lies later and fails when it
    /// plays there. The load goes on as if the first data had come, so
    /// that the events do not depend on when the threads met the damage.
    late: Option<Failure>,
    suspended: bool,
    /// The page's media context: its audio output, looked up when the
    /// element plays.
    ctx: MediaContext,
    /// The page's wake-up (the audio output calls it when the device
    /// streams or fails).
    waker: std::sync::Arc<dyn Fn() + Send + Sync>,
    /// The element's place in the audio mixer, while it plays with
    /// audio and the output streams. Then the clock time that the
    /// pipeline gets is the source's audio clock; else it is the page
    /// time (ADR 0047 section 7, "Implementation notes (M14 feature
    /// 8)").
    audio: Option<Source>,
    /// `play()` came and the output was not asked since: the next
    /// request may try a failed output again.
    retry_output: bool,
    /// What the owner saw of the bytes that the network delivered
    /// ([`Fetch::observe_net`], [`Fetch::net_quiet`]).
    quiet: QuietWatch,
    /// The pipeline's no-progress limit.
    stall_limit: std::time::Duration,
    /// The rate of a live stream that the byte source was told last
    /// ([`Fetch::sync_stream_rate`]).
    stream_rate_sent: Option<f64>,
}

fn read_ahead(preload: Preload) -> ReadAhead {
    match preload {
        Preload::Metadata => ReadAhead::METADATA,
        Preload::Auto => ReadAhead::AUTO,
    }
}

/// The bytes that the network delivered as the owner last saw them, and
/// the (real) time of the look at which that number last changed. The
/// count never decreases and moves with every network read, so a stream
/// that delivers (also at the cache's cap, or a few KiB at a time) is
/// never quiet; one that stopped is, a limit after its last byte.
#[derive(Default)]
struct QuietWatch(Option<(u64, std::time::Instant)>);

impl QuietWatch {
    /// Records a look at `now` that saw `received` bytes.
    fn observe(&mut self, received: u64, now: std::time::Instant) {
        match self.0 {
            Some((last, _)) if last == received => {}
            _ => self.0 = Some((received, now)),
        }
    }

    /// Whether the count stood still for `limit` up to `now`. `received`
    /// is the count now: bytes that came after the last look end the
    /// quiet (the look may be older than the query).
    fn quiet(&self, now: std::time::Instant, limit: std::time::Duration, received: u64) -> bool {
        self.0.is_some_and(|(last, since)| {
            last == received && now.saturating_duration_since(since) >= limit
        })
    }
}

impl Fetch {
    /// Opens the pipeline over the resource of `request`.
    pub(crate) fn start(
        ctx: &MediaContext,
        loader: &Loader,
        request: Request,
        video: bool,
        preload: Preload,
    ) -> Fetch {
        let mut options = MediaOptions {
            read_ahead: read_ahead(preload),
            ..MediaOptions::default()
        };
        if let Some(bytes) = ctx.cache_limit() {
            // A quarter of a small cache is kept behind the reader.
            options.cache_bytes = bytes;
            options.keep_behind_bytes = options.keep_behind_bytes.min(bytes / 4);
        }
        let origin = (
            request.url.clone(),
            request.mode == swb_net::RequestMode::Cors,
        );
        let resource = loader.open_media_with(request, options);
        let handle = resource.handle();
        // The element and its page wake up when the byte source makes
        // progress and when the pipeline has something to report.
        handle.set_notify(loader.waker());
        drop(resource);
        let mut options = PipelineOptions::new(loader.waker());
        options.video = video;
        options.slots = ctx.slots();
        // Painted from the open; the first layout without a box for the
        // element says otherwise (`DocumentState::update_media_visibility`).
        options.painted = true;
        if let Some(limit) = ctx.stall_limit() {
            options.stall_limit = limit;
        }
        let stall_limit = options.stall_limit;
        let pipeline = Pipeline::open(SourceOpener::net(handle.clone()), options);
        Fetch {
            pipeline,
            handle: Some(handle),
            video,
            request: Some(origin),
            notes: VecDeque::new(),
            metadata_seen: false,
            first_data: false,
            first_data_held: false,
            late: None,
            suspended: false,
            ctx: ctx.clone(),
            waker: loader.waker(),
            audio: None,
            retry_output: false,
            quiet: QuietWatch::default(),
            stall_limit,
            stream_rate_sent: None,
        }
    }

    /// Opens the pipeline of a `MediaSource` (ADR 0048 section 6): the
    /// packet feed over the track buffers of the active buffers
    /// (`video` and `audio`), whose duration is `duration` seconds. The
    /// element has its metadata already (from the initialization
    /// segments): the pipeline's is not a note.
    #[allow(
        clippy::unnecessary_wraps,
        reason = "the interface without the feature has no pipeline"
    )]
    pub(crate) fn start_feed(
        ctx: &MediaContext,
        loader: &Loader,
        tracks: (Option<FeedHandle>, Option<FeedHandle>),
        video: bool,
        duration: f64,
    ) -> Option<Fetch> {
        let mut options = PipelineOptions::new(loader.waker());
        options.video = video;
        options.slots = ctx.slots();
        options.painted = true;
        let source = FeedSource {
            video: tracks.0,
            audio: tracks.1,
        };
        let pipeline = Pipeline::open_feed(source, duration_us(duration), options);
        Some(Fetch {
            pipeline,
            handle: None,
            video,
            request: None,
            notes: VecDeque::new(),
            metadata_seen: true,
            first_data: false,
            first_data_held: false,
            late: None,
            suspended: false,
            ctx: ctx.clone(),
            waker: loader.waker(),
            audio: None,
            retry_output: false,
            quiet: QuietWatch::default(),
            // No byte source: nothing is quiet.
            stall_limit: std::time::Duration::ZERO,
            stream_rate_sent: None,
        })
    }

    /// `endOfStream()` was called, or the source opened again (the
    /// packet feed drains at the end of the data, or not).
    pub(crate) fn set_feed_ended(&mut self, ended: bool) {
        self.pipeline.set_feed_ended(ended);
    }

    /// The duration of the `MediaSource` changed (seconds).
    pub(crate) fn set_duration(&mut self, duration: f64) {
        self.pipeline.set_duration(duration_us(duration));
    }

    // ----- The audio clock (ADR 0047 section 7) -----

    /// The clock time that the pipeline gets at page time `now_us`: the
    /// audio clock of the element's source in the mixer, else the page
    /// time.
    fn clock_now(&self, now_us: i64) -> i64 {
        self.audio.as_ref().map_or(now_us, Source::clock_us)
    }

    /// Whether the element should be in the mixer: it plays, its clock
    /// runs, its audio has samples to count.
    fn wants_mixing(&self) -> bool {
        !self.suspended
            && self.pipeline.is_playing()
            && self.pipeline.is_clock_running()
            && self.pipeline.samples().is_some()
            && !self.pipeline.audio_finished()
    }

    /// Moves the element into or out of the audio mixer, as the state
    /// of its playback and of the output says (at each poll, `play` and
    /// `pause`). It joins when its clock runs and the device streams;
    /// it leaves when its clock stops (a pause, a seek, an underrun, the
    /// end), when its audio ends before the video, when the device
    /// failed (its source is gone), and when the page has no output any
    /// more. Both moves keep the media time (no jump): the clock is
    /// rebased from one source to the other at the same moment.
    fn sync_audio(&mut self, now_us: i64) {
        let Some(output) = self.ctx.output() else {
            self.detach_audio(now_us);
            return;
        };
        match &self.audio {
            Some(source) => {
                if !source.is_live() || !self.wants_mixing() {
                    self.detach_audio(now_us);
                }
            }
            None if self.wants_mixing() => {
                // Nothing can change while the output has failed (until
                // a `play()` may try it again) or the table is full (the
                // 33rd element): do not call `request` (a lock, a
                // tick, a wake-up of the timer thread) and do not move
                // the pipeline between the outputs at every poll.
                match output.phase() {
                    Phase::Failed if !self.retry_output => return,
                    Phase::Running if output.is_full() => return,
                    _ => {}
                }
                // A failed output is tried again by a `play()`, not by
                // the steps of an element that already plays.
                let retry = std::mem::take(&mut self.retry_output);
                output.request(Some(&self.waker), retry);
                if !output.is_ready() {
                    return;
                }
                let Some(ring) = self.pipeline.samples() else {
                    return;
                };
                // The ring is where the media clock is, or ahead of it
                // (silence first) or behind it (frames skipped).
                let lead = lead_frames(&ring, self.pipeline.time_at(now_us));
                self.pipeline.set_output(AudioOutput::External);
                match output.attach(ring, lead) {
                    Some(source) => {
                        let audio_now = source.clock_us();
                        self.pipeline
                            .rebase_clock(ClockSource::Audio, now_us, audio_now);
                        self.audio = Some(source);
                    }
                    // The 33rd element: it stays on the silent output.
                    None => self.pipeline.set_output(AudioOutput::Silent),
                }
            }
            None => {}
        }
    }

    /// Takes the element out of the mixer (its source fades out) and
    /// goes on at page time `now_us` from the media time that the audio
    /// clock had.
    fn detach_audio(&mut self, now_us: i64) {
        let Some(source) = self.audio.take() else {
            return;
        };
        let audio_now = source.clock_us();
        drop(source);
        self.pipeline.set_output(AudioOutput::Silent);
        self.pipeline
            .rebase_clock(ClockSource::Page, audio_now, now_us);
    }

    /// Takes the reports of the pipeline at page time `now_us`.
    pub(crate) fn poll(&mut self, now_us: i64) {
        if self.suspended {
            return;
        }
        self.poll_pipeline(now_us);
        self.sync_stream_rate();
        self.sync_audio(now_us);
    }

    /// Tells the byte source the rate of the media that the demuxer
    /// read, in steps of 1 KiB a second: a live stream's window is
    /// [`swb_net::STREAM_WINDOW_SECONDS`] of media (M16 step 3a). A
    /// resource that is no live stream ignores it.
    fn sync_stream_rate(&mut self) {
        let Some(handle) = &self.handle else {
            return;
        };
        let rate = self
            .pipeline
            .input_rate()
            .map(|r| (r / 1024.0).round() * 1024.0)
            .filter(|r| *r > 0.0);
        if rate != self.stream_rate_sent {
            self.stream_rate_sent = rate;
            handle.set_stream_rate(rate);
        }
    }

    fn poll_pipeline(&mut self, now_us: i64) {
        let clock_now = self.clock_now(now_us);
        for report in self.pipeline.update(clock_now) {
            match report {
                // A media source's element has its metadata from the
                // initialization segments.
                Report::Metadata(_) if self.handle.is_none() => {}
                Report::Metadata(m) => {
                    self.metadata_seen = true;
                    let timeline = m.timeline;
                    if let Some(handle) = &self.handle {
                        handle.set_duration(timeline.duration_us.map(us_to_seconds));
                    }
                    self.notes.push_back(Note::Metadata(Meta {
                        duration: timeline.duration_us.map_or(f64::INFINITY, us_to_seconds),
                        start: us_to_seconds(timeline.start_us),
                        size: m.natural_size().filter(|&(w, h)| w > 0 && h > 0),
                        seekable: m.info.seekable,
                        has_audio: m.info.audio.is_some(),
                    }));
                }
                Report::FirstFrame => {
                    self.first_data = true;
                    self.notes.push_back(Note::FirstData);
                }
                Report::Error(error) => {
                    let mut failure = self.failure(&error);
                    if self.metadata_seen {
                        failure.at_us = self.pipeline.failed_at();
                        self.late = Some(failure);
                        // A note of the first data that a seek holds
                        // (`Fetch::seek`) comes now: the failed
                        // pipeline never reports the end of that seek.
                        if !self.first_data || std::mem::take(&mut self.first_data_held) {
                            self.first_data = true;
                            self.notes.push_back(Note::FirstData);
                        }
                    } else {
                        self.notes.push_back(Note::Failed(failure));
                    }
                }
                Report::SeekDone { media_us } => {
                    self.notes
                        .push_back(Note::SeekDone(us_to_seconds(media_us)));
                    if std::mem::take(&mut self.first_data_held) {
                        self.notes.push_back(Note::FirstData);
                    }
                }
                Report::TimeUpdate { .. } => self.notes.push_back(Note::TimeUpdate),
                Report::Underrun { .. } => self.notes.push_back(Note::Underrun),
                Report::Resumed { .. } => self.notes.push_back(Note::Resumed),
                Report::Ended { .. } => self.notes.push_back(Note::Ended),
                Report::Duration { duration_us } => {
                    self.notes
                        .push_back(Note::Duration(us_to_seconds(duration_us)));
                }
                Report::Resize { size } => self.notes.push_back(Note::Resize(size)),
                // Buffered ranges are read live.
                Report::Buffered(_) => {}
            }
        }
    }

    /// The failure that `error` is, in the element's terms (ADR 0047
    /// section 10: Chromium's messages).
    fn failure(&self, error: &MediaError) -> Failure {
        let bytes_arrived = self.handle.as_ref().is_none_or(|h| h.error().is_none());
        let (code, message) = if bytes_arrived {
            match error {
                    MediaError::NotMedia(_) => (
                        4,
                        "PipelineStatus::DEMUXER_ERROR_COULD_NOT_OPEN: FFmpegDemuxer: open context failed"
                            .to_owned(),
                    ),
                    MediaError::Unsupported(_) => (
                        4,
                        "PipelineStatus::DEMUXER_ERROR_NO_SUPPORTED_STREAMS: FFmpegDemuxer: no supported streams"
                            .to_owned(),
                    ),
                    MediaError::Decode(_) | MediaError::Seek(_) => (
                        3,
                        format!(
                            "PipelineStatus::PIPELINE_ERROR_DECODE: {} decode error!",
                            if self.video { "video" } else { "audio" }
                        ),
                    ),
                    MediaError::Source(_) => (
                        2,
                        "PipelineStatus::PIPELINE_ERROR_READ: FFmpegDemuxer: data source error"
                            .to_owned(),
                    ),
                }
        } else {
            // The request failed (a status, CORS, a refused
            // connection): Chromium's message for every such load.
            (4, FORMAT_ERROR.to_owned())
        };
        Failure {
            code,
            message,
            bytes_arrived,
            at_us: None,
        }
    }

    /// The next note, in the order of the reports.
    pub(crate) fn next_note(&mut self) -> Option<Note> {
        self.notes.pop_front()
    }

    /// Whether a note waits.
    pub(crate) fn has_notes(&self) -> bool {
        !self.notes.is_empty()
    }

    /// Whether the next note is the first data.
    pub(crate) fn front_is_first_data(&self) -> bool {
        matches!(self.notes.front(), Some(Note::FirstData))
    }

    /// Whether the next note is the metadata and the byte source has not
    /// read enough for it ([`SETTLE_BYTES`], or all of the resource).
    pub(crate) fn net_unsettled(&self) -> bool {
        if !matches!(self.notes.front(), Some(Note::Metadata(_))) {
            return false;
        }
        let Some(handle) = &self.handle else {
            return false;
        };
        let stats = handle.stats();
        // A source that delivers nothing for the pipeline's limit has
        // settled too: nothing more comes (M16 step 2b). Until then the
        // owner waits, and the limit applies.
        !(stats.idle
            || stats.cached_bytes >= SETTLE_BYTES
            || self.pipeline.input_starved()
            || self.net_quiet())
    }

    /// The owner's look at the byte source (called at each step of the
    /// element, M16 step 2b): records the bytes that the network
    /// delivered, for [`Fetch::net_quiet`]. It changes nothing else.
    pub(crate) fn observe_net(&mut self) {
        if let Some(handle) = &self.handle {
            self.quiet
                .observe(handle.stats().received_bytes, std::time::Instant::now());
        }
    }

    /// Whether the owner waits for the byte source (in virtual time it
    /// holds the page while the source is neither idle, starved nor
    /// quiet): the metadata waits for the source to settle
    /// ([`Fetch::net_unsettled`]), or the `suspend` of the network is due
    /// (`meta_known`: the element has its metadata; `suspend_sent`: it
    /// sent `suspend`). A query.
    pub(crate) fn net_held(&self, meta_known: bool, suspend_sent: bool) -> bool {
        if !meta_known {
            return self.net_unsettled();
        }
        let Some(handle) = &self.handle else {
            return false;
        };
        !suspend_sent && !handle.stats().idle && !self.pipeline.input_starved() && !self.net_quiet()
    }

    /// The owner waits for the byte source ([`Fetch::net_held`]): the
    /// pipeline's no-progress limit applies as for pending work, and its
    /// watchdog wakes the owner after the limit (virtual time then goes
    /// on). Like [`Fetch::pending`] it registers the owner's need, so it
    /// comes after it in the owner's question: `pending` withdraws the
    /// need when the pipeline has no pending work.
    pub(crate) fn await_net(&self) {
        self.pipeline.await_input();
    }

    /// Whether the byte source has delivered no byte for the pipeline's
    /// no-progress limit of real time, as the last looks
    /// ([`Fetch::observe_net`]) saw it, while the connection is open.
    /// The owner that waits for the source in virtual time (the metadata
    /// and the data that are held until the source settles, the
    /// `suspend` of the network) stops waiting then: a server that
    /// stopped is no work for the page (M16 step 2b). It changes nothing.
    pub(crate) fn net_quiet(&self) -> bool {
        self.handle.as_ref().is_some_and(|h| {
            self.quiet.quiet(
                std::time::Instant::now(),
                self.stall_limit,
                h.stats().received_bytes,
            )
        })
    }

    /// Whether the byte source stopped fetching (a media source has
    /// none: true).
    pub(crate) fn net_idle(&self) -> bool {
        self.handle.as_ref().is_none_or(|h| h.stats().idle)
    }

    /// Whether the byte source knows the size of the resource (it reads
    /// ahead by the read-ahead, not by the window of a live stream:
    /// `swb_net` `State::is_live_stream`).
    pub(crate) fn has_size(&self) -> bool {
        self.handle
            .as_ref()
            .is_some_and(|h| h.stats().size.is_some())
    }

    /// The bytes that the network delivered so far (the count grows by
    /// each network read, not by whole blocks: a stream that trickles
    /// moves it; a media source has no network: 0).
    pub(crate) fn net_received(&self) -> u64 {
        self.handle.as_ref().map_or(0, |h| h.stats().received_bytes)
    }

    /// Whether the pipeline's demux thread waits in the byte source for
    /// data now.
    pub(crate) fn input_waiting(&self) -> bool {
        !self.suspended && self.pipeline.input_waiting()
    }

    /// Whether the demux thread has waited for data for the pipeline's
    /// limit: the pipeline has no pending work then (virtual time goes
    /// on).
    pub(crate) fn input_starved(&self) -> bool {
        self.pipeline.input_starved()
    }

    /// Whether the pipeline has not decoded what the owner needs next
    /// (it opens), or waits for a place that is being handed on (the
    /// threads of a run that ended are ending): virtual time waits.
    pub(crate) fn pending(&self) -> bool {
        // `awaits_handover` is read first. While the pipeline waits for
        // a place, `has_pending_work` is false. If the handover ended
        // between the two reads (`has_pending_work` first), both would
        // be false although the pipeline now has the place and work to
        // do. Read in this order, a handover that ends after the first
        // read is seen by the second.
        !self.suspended
            && (self.pipeline.awaits_handover()
                || self.pipeline.has_pending_work()
                || self.pipeline.has_unread_reports())
    }

    /// Whether the decoded data is enough to play through; a failure
    /// after the first data counts as enough (the error comes with the
    /// playback).
    pub(crate) fn enough(&self) -> bool {
        self.suspended || self.late.is_some() || self.pipeline.has_enough_data()
    }

    /// `buffered`, in seconds, for a duration of `duration`: the whole
    /// timeline once the byte source holds all of the resource (Chromium,
    /// measured: a truncated or damaged file that arrived whole is
    /// buffered to its duration), else the ranges that the demuxer read,
    /// clamped to the duration.
    pub(crate) fn buffered(&self, duration: f64) -> Vec<(f64, f64)> {
        let Some(handle) = &self.handle else {
            return Vec::new();
        };
        let stats = handle.stats();
        if stats.idle
            && stats
                .size
                .is_some_and(|size| stats.cached_bytes as u64 >= size)
            && duration.is_finite()
            && duration > 0.0
        {
            return vec![(0.0, duration)];
        }
        // A live stream whose cache evicted its oldest bytes (64 MiB: 35
        // minutes at 256 kbit/s) holds the data from `start` only: the
        // earlier time is gone (M16 step 3b1; 0 for every other
        // resource).
        let start = self.stream_start();
        let mut ranges: Vec<(f64, f64)> = self
            .pipeline
            .buffered()
            .into_iter()
            .map(|(a, b)| (us_to_seconds(a).max(start), us_to_seconds(b).min(duration)))
            .filter(|(a, b)| a < b)
            .collect();
        // An audio file's `buffered` is the data that the byte source
        // holds, by the file's average rate (Chromium: the bytes that
        // the loader read), not only what the demuxer read: step 2a cut
        // the demuxer's backlog to 2 s (M16 step 3a). A video keeps the
        // demuxer's ranges (its backlog is large).
        if !self.video
            && stats.seekable
            && let Some(size) = stats.size.filter(|&s| s > 0)
            && duration.is_finite()
            && duration > 0.0
        {
            let scale = duration / size as f64;
            ranges.extend(
                handle
                    .cached_ranges()
                    .into_iter()
                    .map(|(a, b)| (a as f64 * scale, (b as f64 * scale).min(duration)))
                    .filter(|(a, b)| a < b),
            );
            ranges.sort_by(|x, y| x.0.total_cmp(&y.0));
            let mut joined: Vec<(f64, f64)> = Vec::new();
            for range in ranges {
                match joined.last_mut() {
                    Some(last) if range.0 <= last.1 + JOIN_GAP_S => {
                        last.1 = last.1.max(range.1);
                    }
                    _ => joined.push(range),
                }
            }
            ranges = joined;
        }
        ranges
    }

    /// The media time (seconds) where the data of a live stream starts:
    /// the time of the first byte that the byte source's cache still
    /// holds, by the average rate of the packets read so far (exact for a
    /// constant bit rate); 0 until the cache evicted bytes and for every
    /// resource that can seek (M16 step 3b1). `buffered` and `seekable`
    /// start here, and a seek before it goes here.
    pub(crate) fn stream_start(&self) -> f64 {
        let Some(handle) = &self.handle else {
            return 0.0;
        };
        match handle.stats().cache_start {
            0 => 0.0,
            start => self.pipeline.time_of_byte(start).map_or(0.0, us_to_seconds),
        }
    }

    /// Whether the pipeline runs: it can suspend.
    pub(crate) fn can_suspend(&self) -> bool {
        !self.suspended && !self.pipeline.is_failed() && !self.pipeline.is_waiting()
    }

    /// Closes the threads of the pipeline and gives its place to the
    /// next one; the metadata, the position and the byte cache stay.
    pub(crate) fn suspend(&mut self, now_us: i64) {
        self.pipeline.suspend(self.clock_now(now_us));
        self.detach_audio(now_us);
        self.suspended = true;
    }

    /// The pipeline is suspended.
    pub(crate) fn is_suspended(&self) -> bool {
        self.suspended
    }

    /// Tells the byte source what to read ahead.
    pub(crate) fn set_preload(&mut self, preload: Preload) {
        if let Some(handle) = &self.handle {
            handle.set_read_ahead(read_ahead(preload));
        }
    }

    /// Starts the media clock at clock time `now_us`; a suspended
    /// pipeline opens again (ADR 0047 section 6).
    pub(crate) fn play(&mut self, now_us: i64) {
        self.suspended = false;
        self.retry_output = true;
        self.pipeline.play(self.clock_now(now_us));
        self.sync_audio(now_us);
    }

    /// Stops the media clock at page time `now_us`; the element leaves
    /// the audio mixer.
    pub(crate) fn pause(&mut self, now_us: i64) {
        if !self.suspended {
            self.pipeline.pause(self.clock_now(now_us));
            self.detach_audio(now_us);
        }
    }

    /// Seeks to `target_us` (a suspended pipeline opens again); `live`
    /// says whether the element treats the resource as a live stream
    /// ([`Element::is_live`](super::Element::is_live)): the pipeline then
    /// plays from the target of a source that cannot seek (an element that
    /// reads no video). False
    /// when the pipeline failed: it cannot seek. A seek that ended and
    /// that the element has not read is dropped: the new one replaces it.
    /// A note of the first data that the element has not read yet (the
    /// first frame was decoded before the seek that the metadata brings:
    /// a position that a script set, a `#t=` fragment) moves behind the
    /// end of the seek, where it is when the first frame comes after the
    /// seek; the order of the notes does not depend on which thread was
    /// faster (Chromium: `seeked` before `loadeddata`).
    pub(crate) fn seek(&mut self, target_us: i64, live: bool) -> bool {
        if self.pipeline.is_failed() {
            return false;
        }
        self.suspended = false;
        self.notes.retain(|n| !matches!(n, Note::SeekDone(_)));
        if let Some(at) = self.notes.iter().position(|n| matches!(n, Note::FirstData)) {
            self.notes.remove(at);
            self.first_data_held = true;
        }
        self.pipeline.set_live_stream(live);
        self.pipeline.seek(target_us);
        // The clock stops at the seek, and the ring is discarded: the
        // element leaves the mixer and joins again when the clock runs.
        // (A clock that is stopped has no time to rebase.)
        self.detach_audio(0);
        true
    }

    /// The playback position at page time `now_us`, in seconds.
    pub(crate) fn position_at(&self, now_us: i64) -> f64 {
        us_to_seconds(self.pipeline.time_at(self.clock_now(now_us)))
    }

    /// Whether the media clock runs: the media time moves with the
    /// clock (not while paused, seeking, in an underrun or suspended).
    pub(crate) fn clock_running(&self) -> bool {
        !self.suspended && self.pipeline.is_clock_running()
    }

    /// The gain of the audio (`volume`, 0 when muted).
    pub(crate) fn set_gain(&mut self, gain: f32) {
        self.pipeline.set_gain(gain);
    }

    /// The page time (ms) of the next frame, `timeupdate` point or end
    /// while the clock runs. With `coarse` (a real-time page), a video
    /// that is not painted has no frame times
    /// ([`swb_media::pipeline::Pipeline::next_wake`]).
    pub(crate) fn next_due(&self, coarse: bool, now_us: i64) -> Option<f64> {
        if self.suspended {
            return None;
        }
        let due = if coarse {
            self.pipeline.next_wake()
        } else {
            self.pipeline.next_due()
        }?;
        // The pipeline's due time is on its clock; the page waits on
        // its own: the audio clock runs at the rate of real time, so the
        // time that is left is the same (ADR 0047 notes of feature 8).
        let due = match &self.audio {
            Some(source) => now_us.saturating_add(due.saturating_sub(source.clock_us())),
            None => due,
        };
        Some(due as f64 / 1000.0)
    }

    /// The failure that came after the metadata.
    pub(crate) fn late(&self) -> Option<&Failure> {
        self.late.as_ref()
    }

    /// The media time (microseconds) of the next `timeupdate` point.
    pub(crate) fn next_timeupdate_us(&self) -> Option<i64> {
        self.pipeline.next_timeupdate()
    }

    /// Whether the note after the next one is the first data.
    pub(crate) fn second_is_first_data(&self) -> bool {
        matches!(self.notes.get(1), Some(Note::FirstData))
    }

    /// Whether the next note is the end of a seek.
    pub(crate) fn front_is_seek_done(&self) -> bool {
        matches!(self.notes.front(), Some(Note::SeekDone(_)))
    }

    /// Adds a note (a seek of a pipeline that cannot seek ends at once).
    pub(crate) fn push_note(&mut self, note: Note) {
        self.notes.push_back(note);
    }

    /// The pixels of the frame shown now, as the last `poll` left it
    /// (`None` before the first frame). A frame that was decoded while
    /// the video was not painted has no pixels: the last frame that was
    /// converted shows until a converted one comes (a video that scrolls
    /// back into view shows its old frame for a moment, not a hole; ADR
    /// 0047 notes of feature 7b).
    pub(crate) fn frame_image(&self) -> Option<std::sync::Arc<swb_paint::Pixmap>> {
        let frame = self.pipeline.current_frame()?;
        frame
            .image
            .clone()
            .or_else(|| self.pipeline.current_image().cloned())
    }

    /// Whether a script may read the frames of this resource in the
    /// document of origin `document` (HTML "CORS-same-origin" of a media
    /// resource): the packets of a `MediaSource` are the page's own. A
    /// resource of the network is clean when the page may read every
    /// response that gave its bytes: each `Range` request has its own
    /// redirects, so the byte source keeps that fact for all of them
    /// ([`MediaHandle::cors_same_origin`]); the URL of one response does not
    /// say it. The URL of the first response is compared as well, as for an
    /// image ([`crate::resources::response_origin_clean`]): that check is
    /// against the document that reads now. A `data:` URL is clean, a
    /// `file:` URL is not.
    pub(crate) fn origin_clean(&self, document: &swb_net::Origin) -> bool {
        let Some((url, cors)) = &self.request else {
            return true;
        };
        let by_url = |url: &swb_net::Url| crate::resources::response_origin_clean(document, url);
        let Some(handle) = &self.handle else {
            return by_url(url);
        };
        match handle.cors_same_origin() {
            Some(false) => false,
            Some(true) => *cors || by_url(&handle.final_url().unwrap_or_else(|| url.clone())),
            None => by_url(url),
        }
    }

    /// Whether the video is painted: frames that are not are decoded
    /// but not converted (ADR 0047 section 6, "Hidden elements"). A
    /// suspended pipeline whose frame has no pixels (decoded while it was
    /// not painted, or dropped by the budget of retained frames) opens
    /// again to show the frame at its position (M14 feature 10a).
    pub(crate) fn set_painted(&mut self, painted: bool) {
        self.pipeline.set_painted(painted);
        if self.suspended && !self.pipeline.is_suspended() {
            self.suspended = false;
        }
    }

    /// See [`Pipeline::refresh_playing_frame`].
    pub(crate) fn refresh_playing_frame(&mut self) {
        self.pipeline.refresh_playing_frame();
    }

    /// The bytes of the frame that the element keeps while its pipeline
    /// holds no place (the budget of retained frames, M14 feature 10a).
    pub(crate) fn retained_bytes(&self) -> u64 {
        self.pipeline.retained_image_bytes().unwrap_or(0)
    }

    /// Drops the frame that the element keeps while its pipeline holds no
    /// place; it comes back when the video is painted again
    /// ([`Fetch::set_painted`]). False if there was none to drop.
    pub(crate) fn drop_retained_frame(&mut self) -> bool {
        self.pipeline.drop_retained_image()
    }

    /// Replaces the frame that the element keeps while its pipeline
    /// holds no place by a reduced copy of it, for the box (review fixes
    /// of 10a). False if there was none to replace.
    pub(crate) fn reduce_retained_frame(
        &mut self,
        copy: std::sync::Arc<swb_paint::Pixmap>,
    ) -> bool {
        self.pipeline.reduce_retained_image(copy)
    }

    /// The size of the full frame while the element shows a reduced copy.
    pub(crate) fn reduced_from(&self) -> Option<(u32, u32)> {
        self.pipeline.reduced_from()
    }

    /// The reduced copy is too small for the box now: the frame at the
    /// position is decoded again at full size (the quiet seek; a
    /// suspended pipeline opens again).
    pub(crate) fn restore_full_frame(&mut self) {
        self.pipeline.restore_full_image();
        if self.suspended && !self.pipeline.is_suspended() {
            self.suspended = false;
        }
    }

    /// The frames converted so far (tests).
    pub(crate) fn frames_converted(&self) -> u64 {
        self.pipeline.stats().frames_converted
    }

    /// Whether a poll at clock time `now_us` would show a frame with
    /// pixels that is not the one shown (the frame decision of the GUI;
    /// see [`Pipeline::frame_due`]).
    pub(crate) fn frame_due(&self, now_us: i64) -> bool {
        !self.suspended && self.pipeline.frame_due(self.clock_now(now_us))
    }

    /// The frame that is current and the media time at page time
    /// `now_us`, while the video plays (the frame log's sync trace).
    pub(crate) fn sync_sample(&self, now_us: i64) -> Option<super::MediaSync> {
        if self.suspended || !self.pipeline.is_playing() || !self.pipeline.is_clock_running() {
            return None;
        }
        let frame = self.pipeline.current_frame()?;
        Some(super::MediaSync {
            pts_us: frame.pts_us,
            media_us: self.pipeline.time_at(self.clock_now(now_us)),
            audio_clock: self.audio.is_some(),
        })
    }

    /// The counters of the pipeline.
    pub(crate) fn counters(&self) -> MediaCounters {
        let quality = self.pipeline.quality();
        let stats = self.pipeline.stats();
        MediaCounters {
            shown: quality.total_frames.saturating_sub(quality.dropped_frames),
            dropped: quality.dropped_frames,
            decoded: stats.frames_decoded,
            converted: stats.frames_converted,
        }
    }
}

#[cfg(test)]
mod quiet_tests {
    use std::time::{Duration, Instant};

    use super::QuietWatch;

    /// A stream that delivers is never quiet, however small its pieces
    /// (a trickle of 2 KiB every 300 ms) and however long it goes on; one
    /// that stopped is quiet a limit after its last byte; a byte
    /// ends the quiet.
    #[test]
    fn a_stream_that_delivers_is_not_quiet_and_one_that_stopped_is() {
        let limit = Duration::from_secs(10);
        let start = Instant::now();
        let mut watch = QuietWatch::default();
        // Before the first look nothing is known.
        assert!(!watch.quiet(start + limit * 5, limit, 0));
        let mut received = 0u64;
        for i in 0..200u32 {
            received += 2048;
            let now = start + Duration::from_millis(300) * i;
            watch.observe(received, now);
            assert!(!watch.quiet(now, limit, received));
            // Looks in between that see no new byte do not start a count
            // that outlasts the next one.
            assert!(!watch.quiet(now + Duration::from_millis(299), limit, received));
        }
        let last = start + Duration::from_millis(300) * 199;
        // The stream stops: the count stands, the looks go on.
        for secs in 1..10 {
            watch.observe(received, last + Duration::from_secs(secs));
            assert!(!watch.quiet(last + Duration::from_secs(secs), limit, received));
        }
        watch.observe(received, last + limit);
        assert!(watch.quiet(last + limit, limit, received));
        // Bytes that came after the last look end the quiet at once,
        // before the next look.
        assert!(!watch.quiet(last + limit, limit, received + 1));
        // A byte ends it.
        received += 1;
        watch.observe(received, last + limit + Duration::from_secs(1));
        assert!(!watch.quiet(last + limit + Duration::from_secs(1), limit, received));
    }
}
