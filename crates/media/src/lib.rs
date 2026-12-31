//! Media playback (ADR 0047): byte sources, the metadata of a media file,
//! and its decoding into RGBA frames and 48 kHz stereo `f32` samples.
//!
//! With the feature `ffmpeg` (on in `swb --features media`), `Demux` opens
//! a `ByteSource` through FFmpeg (`swb-media-ffi`) and reports its
//! metadata; `MediaFile` is the in-order reference decode of the tests (it
//! decodes the frames and samples in order and after a seek; the pipeline
//! does not use it). `Demux`, `VideoDecoder` and `AudioDecoder` are `Send`;
//! [`pipeline::Pipeline`] runs the demuxer and the audio on one thread and
//! the video on another, with bounded queues, the media clock,
//! synchronization, seeking and virtual time (ADR 0047 sections 6 and 7).
//! Without the feature only the byte sources, the metadata types, the
//! color rules, the timeline rules ([`timeline`]), the media clock, the
//! sample ring and the audio output ([`output`]: the mixer, the audio clock
//! and the device behind a trait; the PipeWire device needs the feature
//! `pipewire`) exist.
//!
//! Media Source Extensions (ADR 0048): [`mse`] (in every build) has the
//! fragmented-MP4 segment parser, the coded frame processing and the track
//! buffers of a `SourceBuffer`; with the feature `ffmpeg`, `feed.rs` (the
//! packet feed) reads the track buffers for a [`pipeline::Pipeline`] as a
//! demuxer reads a file, and the decoders open from the configuration of
//! the initialization segment.
//!
//! This crate is safe Rust; the C boundary and all `unsafe` code are in
//! `swb-media-ffi`.

mod can_play;
mod clock;
mod error;
mod info;
pub mod mse;
mod orientation;
mod origin;
pub mod output;
mod ring;
mod source;

#[cfg(feature = "net")]
mod net_source;

#[cfg(feature = "ffmpeg")]
mod av1;
#[cfg(feature = "ffmpeg")]
mod decode;
#[cfg(feature = "ffmpeg")]
mod feed;
#[cfg(feature = "ffmpeg")]
mod file;
#[cfg(all(feature = "ffmpeg", target_os = "macos"))]
mod hevc;
#[cfg(feature = "ffmpeg")]
pub mod pipeline;
#[cfg(feature = "ffmpeg")]
mod seek;

pub use can_play::{CanPlay, can_play_type};
pub use clock::{ClockSource, MediaClock};
pub use error::MediaError;
pub use info::{
    AudioTrack, Codec, ColorTags, Conversion, Matrix, MatrixTag, MediaInfo, RangeTag,
    UNTAGGED_BT709_LINES, VideoTrack, conversion, natural_size,
};
pub use orientation::Orientation;
pub use origin::{Timeline, timeline};
pub use ring::{RingBase, SampleRing};
pub use source::{ByteSource, FileSource, MemorySource, ReadyProbe};

#[cfg(feature = "net")]
pub use net_source::NetSource;

#[cfg(feature = "ffmpeg")]
pub use decode::{AudioChunk, AudioDecoder, Demux, Packet, RawVideoFrame, Receive, VideoDecoder};
#[cfg(feature = "ffmpeg")]
pub use feed::{FeedSource, START_GAP_US};
#[cfg(feature = "ffmpeg")]
pub use file::{Decoded, MediaFile, VideoFrame};

/// The limits for hostile media (ADR 0047 section 11).
pub mod limits {
    /// A file with more streams fails to open (FFmpeg's `max_streams`).
    pub const MAX_STREAMS: u32 = 16;
    /// The bytes that the demuxer reads to find the streams (`probesize`).
    pub const PROBE_BYTES: u64 = 5_000_000;
    /// The media time that the demuxer reads to find the streams
    /// (`max_analyze_duration`), in microseconds.
    pub const MAX_ANALYZE_US: i64 = 5_000_000;
    /// The largest width and height of a video, in pixels.
    pub const MAX_DIMENSION: u32 = 16_384;
    /// The most pixels of a video frame (8192 x 4352).
    pub const MAX_PIXELS: u64 = 8192 * 4352;
    /// The most audio channels of a stream.
    pub const MAX_CHANNELS: u32 = 8;
    /// The lowest sample rate of a stream.
    pub const MIN_SAMPLE_RATE: u32 = 8_000;
    /// The highest sample rate of a stream.
    pub const MAX_SAMPLE_RATE: u32 = 384_000;
    /// The largest single allocation of FFmpeg (`av_max_alloc`).
    pub const MAX_ALLOC: usize = 512 << 20;
    /// Videos below this many pixels decode on one thread; larger ones use
    /// up to `MAX_DECODE_THREADS` (ADR 0047 section 6).
    pub const ONE_THREAD_BELOW_PIXELS: u64 = 1280 * 720;
    /// The most decode threads of a video.
    pub const MAX_DECODE_THREADS: u32 = 8;
    /// Videos above this many pixels (the 4K frame, 3840 x 2160) decode on
    /// at most `FEW_DECODE_THREADS` (M14 feature 10a): each frame thread of
    /// FFmpeg holds a decoded frame of its own, 53.5 MB at the size limit,
    /// which the frame budget of the pipelines does not count.
    pub const FEW_THREADS_ABOVE_PIXELS: u64 = 3840 * 2160;
    /// The most decode threads of a video above `FEW_THREADS_ABOVE_PIXELS`.
    pub const FEW_DECODE_THREADS: u32 = 2;
}

/// The sample rate of decoded audio.
pub const OUTPUT_RATE: u32 = 48_000;
/// The channels of decoded audio (interleaved).
pub const OUTPUT_CHANNELS: u32 = 2;

/// The owner's wake-up: called from the threads of a pipeline when a report
/// is ready or data that the owner waits for was decoded, and from the audio
/// output when a device streams or failed (like the network's wake-up of the
/// event loop).
pub type Notify = std::sync::Arc<dyn Fn() + Send + Sync>;

/// Whether this build has media support (the feature `ffmpeg`).
pub const ENABLED: bool = cfg!(feature = "ffmpeg");

/// One line per media component of this build, for `swb --version`
/// (ADR 0047 section 2). Empty without media support.
pub fn version_lines() -> Vec<String> {
    #[cfg_attr(
        not(any(feature = "ffmpeg", feature = "pipewire")),
        allow(unused_mut, reason = "the lines come from the features")
    )]
    let mut lines = Vec::new();
    #[cfg(feature = "ffmpeg")]
    {
        use swb_media_ffi::ffmpeg;
        // `--prefix` names the directory of the build; the options are the
        // pinned ones.
        let configure: Vec<String> = ffmpeg::configuration()
            .split_whitespace()
            .filter(|o| !o.starts_with("--prefix="))
            .map(|o| o.replace('\'', ""))
            .collect();
        lines.push(format!(
            "FFmpeg {} (LGPL-2.1-or-later; configure: {})",
            ffmpeg::version(),
            configure.join(" ")
        ));
    }
    #[cfg(all(feature = "pipewire", target_os = "macos"))]
    lines.extend(["Core Audio (the audio output of macOS, linked dynamically)".to_owned()]);
    #[cfg(all(feature = "pipewire", not(target_os = "macos")))]
    lines.push(format!(
        "PipeWire (MIT; the system's libpipewire, linked dynamically; headers {})",
        swb_media_ffi::pipewire::HEADERS_VERSION
    ));
    lines
}

/// The license texts of the media components of this build, as (title,
/// text), for `swb --licenses`. Empty without media support.
pub fn license_texts() -> Vec<(&'static str, &'static str)> {
    #[cfg(feature = "ffmpeg")]
    {
        vec![(
            "GNU Lesser General Public License, version 2.1 (FFmpeg)",
            include_str!("../../../licenses/LGPL-2.1.txt"),
        )]
    }
    #[cfg(not(feature = "ffmpeg"))]
    {
        Vec::new()
    }
}
