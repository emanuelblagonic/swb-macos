//! Without the feature: nothing is fetched.

use super::{FORMAT_ERROR, Failure, Loader, MediaContext, MediaCounters, Note, Preload, Request};

/// A load that fails at once.
pub(crate) struct Fetch {
    failed: Option<Failure>,
}

impl Fetch {
    /// Starts the load of `request`: it fails with code 4, without a
    /// request.
    pub(crate) fn start(
        _ctx: &MediaContext,
        _loader: &Loader,
        _request: Request,
        _video: bool,
        _preload: Preload,
    ) -> Fetch {
        Fetch {
            failed: Some(Failure {
                code: 4,
                message: FORMAT_ERROR.to_owned(),
                bytes_arrived: false,
                at_us: None,
            }),
        }
    }

    /// No pipeline for a `MediaSource` either (no buffer can be added
    /// without the feature).
    pub(crate) fn start_feed(
        _ctx: &MediaContext,
        _loader: &Loader,
        _tracks: (
            Option<swb_media::mse::FeedHandle>,
            Option<swb_media::mse::FeedHandle>,
        ),
        _video: bool,
        _duration: f64,
    ) -> Option<Fetch> {
        None
    }

    /// No pipeline.
    pub(crate) fn set_feed_ended(&mut self, _ended: bool) {}

    /// No pipeline.
    pub(crate) fn set_duration(&mut self, _duration: f64) {}

    /// Lets the fetch look at its pipeline (`now_us`, the page clock).
    pub(crate) fn poll(&mut self, _now_us: i64) {}

    /// The next note.
    pub(crate) fn next_note(&mut self) -> Option<Note> {
        self.failed.take().map(Note::Failed)
    }

    /// Whether a note waits.
    pub(crate) fn has_notes(&self) -> bool {
        self.failed.is_some()
    }

    /// Whether the next note is the first data.
    pub(crate) fn front_is_first_data(&self) -> bool {
        false
    }

    /// Whether the next note is the metadata and the byte source has
    /// not read enough for it yet.
    pub(crate) fn net_unsettled(&self) -> bool {
        false
    }

    /// Whether the byte source stopped (the cache holds what the
    /// read-ahead asks for, or all of the resource).
    pub(crate) fn net_idle(&self) -> bool {
        true
    }

    /// No byte source, no size.
    pub(crate) fn has_size(&self) -> bool {
        false
    }

    /// Whether the pipeline still opens (it has pending work).
    pub(crate) fn pending(&self) -> bool {
        false
    }

    /// No byte source, no bytes.
    pub(crate) fn net_received(&self) -> u64 {
        0
    }

    /// No byte source, nothing to observe.
    pub(crate) fn observe_net(&mut self) {}

    /// No byte source, the owner waits for none.
    pub(crate) fn net_held(&self, _meta_known: bool, _suspend_sent: bool) -> bool {
        false
    }

    /// No byte source, nothing to wait for.
    pub(crate) fn await_net(&self) {}

    /// No pipeline, nothing waits for input.
    pub(crate) fn input_waiting(&self) -> bool {
        false
    }

    /// No pipeline, nothing waits for input.
    pub(crate) fn input_starved(&self) -> bool {
        false
    }

    /// No byte source, nothing is quiet.
    pub(crate) fn net_quiet(&self) -> bool {
        false
    }

    /// Whether the data is enough to play through (it needs data
    /// otherwise).
    pub(crate) fn enough(&self) -> bool {
        true
    }

    /// `buffered` for a duration of `duration`, in seconds.
    pub(crate) fn buffered(&self, _duration: f64) -> Vec<(f64, f64)> {
        Vec::new()
    }

    /// The media time (seconds) where a live stream's data starts: 0.
    pub(crate) fn stream_start(&self) -> f64 {
        0.0
    }

    /// Whether the pipeline runs and can suspend.
    pub(crate) fn can_suspend(&self) -> bool {
        false
    }

    /// Closes the pipeline's threads and keeps its state.
    pub(crate) fn suspend(&mut self, _now_us: i64) {}

    /// The pipeline is suspended.
    pub(crate) fn is_suspended(&self) -> bool {
        false
    }

    /// Tells the byte source what to read ahead.
    pub(crate) fn set_preload(&mut self, _preload: Preload) {}

    /// Starts the media clock (no pipeline, no clock).
    pub(crate) fn play(&mut self, _now_us: i64) {}

    /// Stops the media clock.
    pub(crate) fn pause(&mut self, _now_us: i64) {}

    /// Seeks; false when there is no pipeline to do it.
    pub(crate) fn seek(&mut self, _target_us: i64, _live: bool) -> bool {
        false
    }

    /// The playback position at clock time `now_us`, in seconds.
    pub(crate) fn position_at(&self, _now_us: i64) -> f64 {
        0.0
    }

    /// Whether the media clock runs (never: no pipeline).
    pub(crate) fn clock_running(&self) -> bool {
        false
    }

    /// The gain of the audio (`volume`, 0 when muted).
    pub(crate) fn set_gain(&mut self, _gain: f32) {}

    /// The page time (ms) of the next frame, `timeupdate` point or end.
    pub(crate) fn next_due(&self, _coarse: bool, _now_us: i64) -> Option<f64> {
        None
    }

    /// The failure that came after the metadata.
    pub(crate) fn late(&self) -> Option<&Failure> {
        None
    }

    /// The media time (microseconds) of the next `timeupdate` point.
    pub(crate) fn next_timeupdate_us(&self) -> Option<i64> {
        None
    }

    /// Whether the note after the next one is the first data.
    pub(crate) fn second_is_first_data(&self) -> bool {
        false
    }

    /// Whether the next note is the end of a seek.
    pub(crate) fn front_is_seek_done(&self) -> bool {
        false
    }

    /// Adds a note (a seek of a pipeline that cannot seek ends at once).
    pub(crate) fn push_note(&mut self, _note: Note) {}

    /// The pixels of the frame shown now.
    pub(crate) fn frame_image(&self) -> Option<std::sync::Arc<swb_paint::Pixmap>> {
        None
    }

    /// Whether the video is painted (frames are converted).
    pub(crate) fn set_painted(&mut self, _painted: bool) {}

    /// No pipeline, no frame.
    pub(crate) fn refresh_playing_frame(&mut self) {}

    /// No resource, no frame to read.
    pub(crate) fn origin_clean(&self, _document: &swb_net::Origin) -> bool {
        true
    }

    /// No pipeline, no retained frame.
    pub(crate) fn retained_bytes(&self) -> u64 {
        0
    }

    /// No pipeline, no retained frame.
    pub(crate) fn drop_retained_frame(&mut self) -> bool {
        false
    }

    /// No pipeline, no retained frame.
    pub(crate) fn reduce_retained_frame(
        &mut self,
        _copy: std::sync::Arc<swb_paint::Pixmap>,
    ) -> bool {
        false
    }

    /// No pipeline, no reduced frame.
    pub(crate) fn reduced_from(&self) -> Option<(u32, u32)> {
        None
    }

    /// No pipeline.
    pub(crate) fn restore_full_frame(&mut self) {}

    /// The frames converted so far (tests).
    pub(crate) fn frames_converted(&self) -> u64 {
        0
    }

    /// No pipeline, no frame.
    pub(crate) fn frame_due(&self, _now_us: i64) -> bool {
        false
    }

    /// No pipeline, no counters.
    pub(crate) fn counters(&self) -> MediaCounters {
        MediaCounters::default()
    }

    /// No pipeline, nothing to look at.
    pub(crate) fn sync_sample(&self, _now_us: i64) -> Option<super::MediaSync> {
        None
    }
}
