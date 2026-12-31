//! The parts of decoding (ADR 0047 sections 5, 6, 9 and 11): `Demux` reads
//! packets from a byte source, `VideoDecoder` decodes video packets into
//! frames and converts them to RGBA, `AudioDecoder` decodes audio packets
//! into 48 kHz stereo `f32` samples. Each part is `Send`, so the pipeline
//! can run them on different threads; `MediaFile` runs them in order on
//! one.
//!
//! Media Source Extensions (ADR 0048 section 6): the decoders of a media
//! source come from the configuration bytes of its init segments
//! (`VideoDecoder::from_config`, `AudioDecoder::from_config`), its packets
//! from the coded frames of its track buffers (`Packet::from_frame`), in
//! microseconds; [`Input`] is what the pipeline's demux thread reads: a
//! demuxer or the packet feed (`feed.rs`).

use std::io;

use swb_media_ffi::ffmpeg as ff;
use tiny_skia::Pixmap;

use crate::av1::{Av1Decoder, Av1Frame};
#[cfg(target_os = "macos")]
use crate::hevc::{HevcDecoder, HevcFrame};
use crate::info::{
    AudioTrack, Codec, ColorTags, Conversion, Matrix, MatrixTag, MediaInfo, RangeTag, VideoTrack,
    conversion, natural_size,
};
use crate::orientation::Orientation;
use crate::ring::{frames_to_us, us_to_frames};
use crate::{ByteSource, MediaError, OUTPUT_CHANNELS, OUTPUT_RATE, limits, mse};

/// The result of a decoder's `receive` (it mirrors `ff::Received`).
#[derive(Debug)]
pub enum Receive<T> {
    /// A decoded frame or chunk.
    Ready(T),
    /// The decoder needs more packets.
    NeedsInput,
    /// The decoder is drained (after `finish`).
    Ended,
}

/// A packet of compressed data of one stream. It can move to another
/// thread and outlive its demuxer.
pub struct Packet(ff::Packet);

impl Packet {
    /// The stream index.
    pub fn stream(&self) -> usize {
        self.0.info().stream
    }

    /// The presentation time in microseconds, when known.
    pub fn pts_us(&self) -> Option<i64> {
        self.0.info().pts_us
    }

    /// The duration in microseconds, when known.
    pub fn duration_us(&self) -> Option<i64> {
        self.0.info().duration_us
    }

    /// Whether the packet starts a key frame.
    pub fn is_key(&self) -> bool {
        self.0.info().key
    }

    /// The size of the compressed data in bytes.
    pub fn size(&self) -> usize {
        self.0.info().size
    }
}

/// A `ByteSource` as FFmpeg's input.
struct SourceInput(Box<dyn ByteSource>);

impl ff::Input for SourceInput {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }

    fn seek(&mut self, pos: u64) -> io::Result<u64> {
        self.0.seek(pos)
    }

    fn size(&mut self) -> Option<u64> {
        self.0.size()
    }
}

fn matrix_tag(m: ff::MatrixTag) -> MatrixTag {
    match m {
        ff::MatrixTag::Unspecified => MatrixTag::Unspecified,
        ff::MatrixTag::Bt709 => MatrixTag::Bt709,
        ff::MatrixTag::Bt601 => MatrixTag::Bt601,
        ff::MatrixTag::Rgb => MatrixTag::Rgb,
        ff::MatrixTag::Other => MatrixTag::Other,
    }
}

fn range_tag(r: ff::RangeTag) -> RangeTag {
    match r {
        ff::RangeTag::Unspecified => RangeTag::Unspecified,
        ff::RangeTag::Limited => RangeTag::Limited,
        ff::RangeTag::Full => RangeTag::Full,
    }
}

/// A failure of the byte source stays a `Source` error; any other error
/// becomes `other` with the error's text (with its code).
fn map_error(e: &ff::Error, other: fn(String) -> MediaError) -> MediaError {
    if e.source_failed {
        MediaError::Source(e.message.clone())
    } else {
        other(e.to_string())
    }
}

fn decode_error(e: &ff::Error) -> MediaError {
    map_error(e, MediaError::Decode)
}

/// Whether a video size is within the limits of ADR 0047 section 11.
fn size_allowed(width: u32, height: u32) -> bool {
    width <= limits::MAX_DIMENSION
        && height <= limits::MAX_DIMENSION
        && u64::from(width) * u64::from(height) <= limits::MAX_PIXELS
}

fn video_track(index: usize, s: &ff::StreamInfo) -> VideoTrack {
    let orientation = s
        .display_matrix
        .map(Orientation::from_matrix)
        .unwrap_or_default();
    VideoTrack {
        stream: index,
        codec: Codec::from_name(&s.codec),
        profile: s.profile_name.clone(),
        coded_size: (s.width, s.height),
        natural_size: orientation.size(natural_size((s.width, s.height), s.sample_aspect)),
        orientation,
        colors: ColorTags {
            matrix: matrix_tag(s.matrix),
            range: range_tag(s.range),
        },
        pixel_format: s.pixel_format.clone(),
        frame_rate: s.frame_rate,
        start_us: s.start_us,
        duration_us: s.duration_us,
    }
}

fn audio_track(index: usize, s: &ff::StreamInfo) -> AudioTrack {
    AudioTrack {
        stream: index,
        codec: Codec::from_name(&s.codec),
        profile: s.profile_name.clone(),
        sample_rate: s.sample_rate,
        channels: s.channels,
        start_us: s.start_us,
        duration_us: s.duration_us,
    }
}

/// Checks a video's coded size against the limits of ADR 0047 section 11.
fn check_video_size((w, h): (u32, u32)) -> Result<(), MediaError> {
    if size_allowed(w, h) {
        Ok(())
    } else {
        Err(MediaError::Unsupported(format!(
            "the video is {w} x {h} pixels, over the limit"
        )))
    }
}

/// Checks the selected tracks against the limits of ADR 0047 section 11.
fn check_limits(info: &MediaInfo) -> Result<(), MediaError> {
    if let Some(v) = &info.video {
        check_video_size(v.coded_size)?;
    }
    if let Some(a) = &info.audio {
        if a.channels > limits::MAX_CHANNELS {
            return Err(MediaError::Unsupported(format!(
                "the audio has {} channels, over the limit",
                a.channels
            )));
        }
        let rates = limits::MIN_SAMPLE_RATE..=limits::MAX_SAMPLE_RATE;
        if !rates.contains(&a.sample_rate) {
            return Err(MediaError::Unsupported(format!(
                "the audio sample rate {} Hz is outside the limits",
                a.sample_rate
            )));
        }
    }
    Ok(())
}

/// What the demux thread of a pipeline reads its packets from (ADR 0048
/// section 6): a demuxer over a byte source (a media file), or the packet
/// feed over the track buffers of a media source. The decoders, the queues
/// and the clock after it are the same; the seeks and the end of the data
/// differ.
pub(crate) enum Input {
    /// A demuxer over a byte source.
    Demux(Demux),
    /// The packet feed of a media source.
    Feed(crate::feed::Feed),
}

/// The demuxer of a media file: reads the packets of the selected tracks
/// from a byte source. It can move to the pipeline's demux thread.
pub struct Demux {
    demuxer: ff::Demuxer,
    info: MediaInfo,
    error_at_end: Option<String>,
}

impl Demux {
    /// Opens the media file that `source` holds, reads its metadata and
    /// selects its first decodable video and audio streams. Fails with
    /// `NotMedia` when no demuxer opens the bytes, `Unsupported` when no
    /// stream can play or a track is over a limit, and `Source` when the
    /// byte source failed.
    pub fn open(source: Box<dyn ByteSource>) -> Result<Demux, MediaError> {
        ff::init(limits::MAX_ALLOC);
        let demux_limits = ff::DemuxerLimits {
            max_streams: limits::MAX_STREAMS,
            probe_bytes: limits::PROBE_BYTES,
            max_analyze_us: limits::MAX_ANALYZE_US,
        };
        // Not `map_error`: the message of `NotMedia` has no error code.
        let mut demuxer =
            ff::Demuxer::open(Box::new(SourceInput(source)), &demux_limits).map_err(|e| {
                if e.source_failed {
                    MediaError::Source(e.message)
                } else {
                    MediaError::NotMedia(e.message)
                }
            })?;
        let streams = demuxer.streams();
        // FFmpeg reads the packets of AV1 and HEVC; the decoders are others
        // (`av1.rs`, `hevc.rs`).
        let plays = |s: &ff::StreamInfo| match Codec::from_name(&s.codec) {
            Codec::Av1 => true,
            Codec::Hevc => cfg!(target_os = "macos"),
            _ => s.has_decoder,
        };
        let first = |kind: ff::StreamKind| streams.iter().position(|s| s.kind == kind && plays(s));
        let video = first(ff::StreamKind::Video);
        let audio = first(ff::StreamKind::Audio);
        let format = demuxer.format();
        let info = MediaInfo {
            container: format.format_name.clone(),
            duration_us: format.duration_us,
            start_us: format.start_us,
            seekable: format.seekable,
            stream_count: streams.len(),
            video: video.and_then(|i| Some(video_track(i, streams.get(i)?))),
            audio: audio.and_then(|i| Some(audio_track(i, streams.get(i)?))),
        };
        if info.video.is_none() && info.audio.is_none() {
            return Err(MediaError::Unsupported(
                "no audio or video stream that this build can decode".to_owned(),
            ));
        }
        check_limits(&info)?;
        demuxer
            .select(video, audio)
            .map_err(|e| MediaError::NotMedia(e.to_string()))?;
        Ok(Demux {
            demuxer,
            info,
            error_at_end: None,
        })
    }

    /// The metadata, read at the open.
    pub fn info(&self) -> &MediaInfo {
        &self.info
    }

    /// Reads only the packets of the tracks that are on; the demuxer
    /// discards the others.
    pub fn select(&mut self, video: bool, audio: bool) -> Result<(), MediaError> {
        let video = self.info.video.as_ref().filter(|_| video).map(|t| t.stream);
        let audio = self.info.audio.as_ref().filter(|_| audio).map(|t| t.stream);
        self.demuxer
            .select(video, audio)
            .map_err(|e| MediaError::Decode(e.to_string()))
    }

    /// The next packet of a selected track, or `None` at the end. An error
    /// of the demuxer after the open ends the stream (ADR 0047 section 11:
    /// a truncated or corrupt WebM plays to its end); `error_at_end` keeps
    /// its message. A failure of the byte source is an error.
    pub fn read(&mut self) -> Result<Option<Packet>, MediaError> {
        match self.demuxer.read() {
            // A read of the source failed inside the call: the packet (or the
            // end) may be cut short; the failure of the source wins.
            Ok(p) => match self.demuxer.take_source_error() {
                Some(e) => Err(MediaError::Source(e.to_string())),
                None => Ok(p.map(Packet)),
            },
            Err(e) if e.source_failed => Err(MediaError::Source(e.message)),
            Err(e) => {
                log::debug!("media: the demuxer stopped: {e}");
                self.error_at_end = Some(e.to_string());
                Ok(None)
            }
        }
    }

    /// The error of the demuxer that ended the stream, if one did.
    pub fn error_at_end(&self) -> Option<&str> {
        self.error_at_end.as_deref()
    }

    /// Seeks so that the next packet of `stream` is its key frame at or
    /// before `target_us`.
    pub fn seek(&mut self, stream: usize, target_us: i64) -> Result<(), MediaError> {
        self.error_at_end = None;
        self.demuxer
            .seek(stream, target_us)
            .map_err(|e| map_error(&e, MediaError::Seek))
    }

    /// A decoder of the video track (`None` without one), with the threads
    /// of ADR 0047 section 6.
    pub fn video_decoder(&mut self) -> Result<Option<VideoDecoder>, MediaError> {
        let Some(track) = self.info.video.clone() else {
            return Ok(None);
        };
        let (w, h) = track.coded_size;
        let threads = decode_threads(w, h);
        let decoder = match track.codec {
            Codec::Av1 => Frames::Av1(Av1Decoder::new(threads)?),
            #[cfg(target_os = "macos")]
            Codec::Hevc => Frames::Hevc(HevcDecoder::new(&self.demuxer.config(track.stream))?),
            _ => self
                .demuxer
                .decoder(track.stream, threads, limits::MAX_PIXELS)
                .map(Frames::Ffmpeg)
                .map_err(|e| MediaError::Unsupported(format!("video decoder: {e}")))?,
        };
        let mut decoder =
            VideoDecoder::new(decoder, track.stream, track.colors, false, false, None)?;
        decoder.orientation = track.orientation;
        Ok(Some(decoder))
    }

    /// A decoder of the audio track (`None` without one), with output at
    /// 48 kHz stereo.
    pub fn audio_decoder(&mut self) -> Result<Option<AudioDecoder>, MediaError> {
        let Some(track) = &self.info.audio else {
            return Ok(None);
        };
        let stream = track.stream;
        let decoder = self
            .demuxer
            .decoder(stream, 1, limits::MAX_PIXELS)
            .map_err(|e| MediaError::Unsupported(format!("audio decoder: {e}")))?;
        AudioDecoder::new(decoder, stream).map(Some)
    }
}

/// The decode threads of a video of `w` x `h` coded pixels (ADR 0047
/// section 6): one below 1280 x 720, else up to 8 (2 above 4K).
fn decode_threads(w: u32, h: u32) -> u32 {
    let pixels = u64::from(w) * u64::from(h);
    if pixels < limits::ONE_THREAD_BELOW_PIXELS {
        return 1;
    }
    let most = if pixels > limits::FEW_THREADS_ABOVE_PIXELS {
        limits::FEW_DECODE_THREADS
    } else {
        limits::MAX_DECODE_THREADS
    };
    std::thread::available_parallelism()
        .map_or(1, |n| u32::try_from(n.get()).unwrap_or(1))
        .min(most)
}

// ----- Media Source Extensions (ADR 0048 section 6) -----

/// The time scale of the packets and decoders of Media Source Extensions:
/// the track buffers hold microseconds (ADR 0048 section 3), and a
/// conversion back to the track's ticks could be off by one tick.
const MSE_TIMESCALE: u32 = 1_000_000;

/// The stream index of the video track of a media source.
pub(crate) const MSE_VIDEO_STREAM: usize = 0;
/// The stream index of the audio track of a media source.
pub(crate) const MSE_AUDIO_STREAM: usize = 1;

/// The tag of a matrix code (ISO/IEC 23091-2).
pub(crate) fn matrix_of_code(code: u16) -> MatrixTag {
    match code {
        0 => MatrixTag::Rgb,
        1 => MatrixTag::Bt709,
        2 | 3 => MatrixTag::Unspecified,
        5 | 6 => MatrixTag::Bt601,
        _ => MatrixTag::Other,
    }
}

/// The color tags of a `colr` box (ISO/IEC 23091-2 code points): the
/// stream's tags of ADR 0047 section 9; without the box, the frames' tags.
fn colour_tags(colour: Option<&mse::ColourBox>) -> ColorTags {
    let Some(c) = colour else {
        return ColorTags {
            matrix: MatrixTag::Unspecified,
            range: RangeTag::Unspecified,
        };
    };
    ColorTags {
        matrix: matrix_of_code(c.matrix),
        range: if c.full_range {
            RangeTag::Full
        } else {
            RangeTag::Limited
        },
    }
}

/// The metadata of a media source's tracks (the configurations of the
/// track buffers): what a demuxer would report.
pub(crate) fn mse_info(
    video: Option<&mse::TrackConfig>,
    audio: Option<&mse::TrackConfig>,
    duration_us: Option<i64>,
) -> Result<MediaInfo, MediaError> {
    let video = match video.map(|t| (t, &t.detail)) {
        Some((
            t,
            mse::EntryDetail::Video {
                width,
                height,
                colour,
                ..
            },
        )) => Some(VideoTrack {
            stream: MSE_VIDEO_STREAM,
            codec: Codec::H264,
            profile: String::new(),
            coded_size: (*width, *height),
            natural_size: t.natural_size().unwrap_or((*width, *height)),
            orientation: Orientation::default(),
            colors: colour_tags(colour.as_ref()),
            pixel_format: String::new(),
            frame_rate: None,
            start_us: Some(0),
            duration_us,
        }),
        _ => None,
    };
    let audio = match audio.map(|t| &t.detail) {
        Some(mse::EntryDetail::Audio {
            channels,
            sample_rate,
            ..
        }) => Some(AudioTrack {
            stream: MSE_AUDIO_STREAM,
            codec: Codec::Aac,
            profile: String::new(),
            sample_rate: *sample_rate,
            channels: u32::from(*channels),
            start_us: Some(0),
            duration_us,
        }),
        _ => None,
    };
    if video.is_none() && audio.is_none() {
        return Err(MediaError::Unsupported(
            "the media source has no track".to_owned(),
        ));
    }
    let info = MediaInfo {
        container: "mse".to_owned(),
        duration_us,
        start_us: Some(0),
        seekable: true,
        stream_count: usize::from(video.is_some()) + usize::from(audio.is_some()),
        video,
        audio,
    };
    // The sample entry's size was checked at the append; the audio entry's
    // rate and channels are the decoder's business (an AudioSpecificConfig
    // may say otherwise), so only the video is checked here.
    if let Some(v) = &info.video {
        check_video_size(v.coded_size)?;
    }
    Ok(info)
}

impl Packet {
    /// A packet of a coded frame of a track buffer (microseconds). A frame
    /// whose start the append window cut (`trim_us`) keeps its whole bytes:
    /// the packet starts at the frame's original time and the decoder drops
    /// the trimmed samples ([`AudioDecoder::trim_to`]).
    pub(crate) fn from_frame(frame: &mse::Frame) -> Result<Packet, MediaError> {
        let start = frame.pts.saturating_sub(frame.trim_us);
        let dts = frame.dts.saturating_sub(frame.trim_us);
        let timing = ff::PacketTiming {
            pts: Some(start),
            dts: Some(dts),
            duration: frame.duration.saturating_add(frame.trim_us).max(0),
            key: frame.key,
            timescale: MSE_TIMESCALE,
        };
        let data: &[u8] = &frame.bytes;
        ff::Packet::from_bytes(data, timing)
            .map(Packet)
            .map_err(|e| MediaError::Decode(e.to_string()))
    }
}

impl VideoDecoder {
    /// A decoder of a media source's video track from its configuration
    /// (the `avcC` payload), with the threads of ADR 0047 section 6 for its
    /// coded size, and the color tags of its `colr` box. Its frames report
    /// their natural size ([`VideoDecoder::natural_size`]).
    pub(crate) fn from_config(track: &mse::TrackConfig) -> Result<VideoDecoder, MediaError> {
        let mse::EntryDetail::Video {
            width,
            height,
            colour,
            pixel_aspect,
            ..
        } = &track.detail
        else {
            return Err(MediaError::Unsupported(
                "not a video configuration".to_owned(),
            ));
        };
        let decoder = ff::Decoder::from_config(
            ff::CodecId::H264,
            &track.config,
            MSE_TIMESCALE,
            decode_threads(*width, *height),
            limits::MAX_PIXELS,
        )
        .map_err(|e| MediaError::Unsupported(format!("video decoder: {e}")))?;
        VideoDecoder::new(
            Frames::Ffmpeg(decoder),
            MSE_VIDEO_STREAM,
            colour_tags(colour.as_ref()),
            true,
            true,
            *pixel_aspect,
        )
    }
}

impl AudioDecoder {
    /// A decoder of a media source's audio track from its configuration
    /// (the `AudioSpecificConfig`), with output at 48 kHz stereo.
    pub(crate) fn from_config(track: &mse::TrackConfig) -> Result<AudioDecoder, MediaError> {
        if !matches!(track.detail, mse::EntryDetail::Audio { .. }) {
            return Err(MediaError::Unsupported(
                "not an audio configuration".to_owned(),
            ));
        }
        let decoder = ff::Decoder::from_config(
            ff::CodecId::Aac,
            &track.config,
            MSE_TIMESCALE,
            1,
            limits::MAX_PIXELS,
        )
        .map_err(|e| MediaError::Unsupported(format!("audio decoder: {e}")))?;
        AudioDecoder::new(decoder, MSE_AUDIO_STREAM)
    }
}

/// Sends a packet to a decoder; `Ok(false)` when the decoder is full.
fn send(decoder: &mut ff::Decoder, packet: Option<&Packet>) -> Result<bool, MediaError> {
    match decoder.send(packet.map(|p| &p.0)) {
        Ok(ff::Sent::Full) => Ok(false),
        Ok(ff::Sent::Accepted | ff::Sent::Ended) => Ok(true),
        Err(e) => Err(decode_error(&e)),
    }
}

/// The decoder of a video track.
enum Frames {
    Ffmpeg(ff::Decoder),
    /// FFmpeg's demuxers with the AV1 decoder of `av1.rs` (ADR 0207).
    Av1(Av1Decoder),
    /// FFmpeg's demuxers with the decoder of macOS (`hevc.rs`, ADR 0209).
    #[cfg(target_os = "macos")]
    Hevc(HevcDecoder),
}

/// The pixels of a decoded frame.
enum Pixels {
    Ffmpeg(ff::Frame),
    Av1(Av1Frame),
    #[cfg(target_os = "macos")]
    Hevc(HevcFrame),
}

/// A decoded video frame before its conversion to RGBA.
pub struct RawVideoFrame {
    pixels: Pixels,
    /// The size of the decoded frame, before the orientation.
    width: u32,
    height: u32,
    orientation: Orientation,
    colors: ColorTags,
    pts_us: Option<i64>,
    duration_us: Option<i64>,
}

impl RawVideoFrame {
    /// The width and height of the picture in pixels (with the track's
    /// orientation).
    pub fn size(&self) -> (u32, u32) {
        self.orientation.size((self.width, self.height))
    }

    /// The presentation time in microseconds, when known.
    pub fn pts_us(&self) -> Option<i64> {
        self.pts_us
    }

    /// The duration in microseconds, when known.
    pub fn duration_us(&self) -> Option<i64> {
        self.duration_us
    }

    /// The frame's color tags (from the bitstream).
    pub fn colors(&self) -> ColorTags {
        self.colors
    }
}

/// The decoder of a video track. It can move to the pipeline's video
/// thread.
pub struct VideoDecoder {
    decoder: Frames,
    scaler: ff::Scaler,
    stream: usize,
    colors: ColorTags,
    /// A stream and frames without a matrix tag convert with BT.709 at
    /// every size (a media source; Chromium, measured in
    /// `frames-at-paused-times`: the untagged 320 x 240 test stream shows
    /// BT.709 colors in a `MediaSource`, BT.601 as a file).
    untagged_bt709: bool,
    /// A media source's decoder reports the natural size of each frame (the
    /// pixel aspect ratio of its sample entry): the size can change at a new
    /// initialization segment (ADR 0048 section 6, "`resize` and the
    /// natural size"). `None` for a file's decoder, whose size comes with the
    /// metadata only.
    reports_size: bool,
    /// The pixel aspect ratio of the sample entry (`pasp`) of a media
    /// source's decoder.
    pixel_aspect: Option<(u32, u32)>,
    /// The orientation of a file's track. (A media source's is not read.)
    orientation: Orientation,
    /// The pixels of the frame before it turns, for a track with an
    /// orientation.
    stored: Vec<u8>,
}

impl VideoDecoder {
    /// A decoder over `decoder` with a new scaler; the callers (a demuxer's
    /// track, a media source's configuration) pass what differs.
    fn new(
        decoder: Frames,
        stream: usize,
        colors: ColorTags,
        untagged_bt709: bool,
        reports_size: bool,
        pixel_aspect: Option<(u32, u32)>,
    ) -> Result<VideoDecoder, MediaError> {
        let scaler = ff::Scaler::new().map_err(|e| MediaError::Decode(e.to_string()))?;
        Ok(VideoDecoder {
            decoder,
            scaler,
            stream,
            colors,
            untagged_bt709,
            reports_size,
            pixel_aspect,
            orientation: Orientation::default(),
            stored: Vec::new(),
        })
    }

    /// The stream index of the track.
    pub fn stream(&self) -> usize {
        self.stream
    }

    /// The natural size of `frame` (`videoWidth` and `videoHeight` while it
    /// is the current frame) for a media source's decoder; `None` for a
    /// file's.
    pub(crate) fn natural_size(&self, frame: &RawVideoFrame) -> Option<(u32, u32)> {
        self.reports_size
            .then(|| natural_size(frame.size(), self.pixel_aspect))
    }

    /// Sends a packet of the track; `Ok(false)` when the decoder is full
    /// (receive frames, then send the packet again).
    pub fn send(&mut self, packet: &Packet) -> Result<bool, MediaError> {
        match &mut self.decoder {
            Frames::Ffmpeg(d) => send(d, Some(packet)),
            Frames::Av1(d) => d.send(packet.0.data(), packet.0.info()),
            #[cfg(target_os = "macos")]
            Frames::Hevc(d) => d.send(packet.0.data(), packet.0.info()),
        }
    }

    /// Starts the drain at the end of the stream: `receive` then returns the
    /// buffered frames and `Ended`.
    pub fn finish(&mut self) -> Result<(), MediaError> {
        match &mut self.decoder {
            Frames::Ffmpeg(d) => send(d, None).map(|_| ()),
            Frames::Av1(d) => {
                d.finish();
                Ok(())
            }
            #[cfg(target_os = "macos")]
            Frames::Hevc(d) => {
                d.finish();
                Ok(())
            }
        }
    }

    /// Drops the decoder's state and buffered frames (after a seek).
    pub fn flush(&mut self) {
        match &mut self.decoder {
            Frames::Ffmpeg(d) => d.flush(),
            Frames::Av1(d) => d.flush(),
            #[cfg(target_os = "macos")]
            Frames::Hevc(d) => d.flush(),
        }
    }

    /// The next decoded frame. A frame over the size limits is a decode
    /// error (the stream's header can differ from its frames).
    pub fn receive(&mut self) -> Result<Receive<RawVideoFrame>, MediaError> {
        let mut raw = match &mut self.decoder {
            Frames::Ffmpeg(d) => match d.receive() {
                Ok(ff::Received::Frame(f)) => ffmpeg_frame(f)?,
                Ok(ff::Received::NeedsInput) => return Ok(Receive::NeedsInput),
                Ok(ff::Received::Ended) => return Ok(Receive::Ended),
                Err(e) => return Err(decode_error(&e)),
            },
            Frames::Av1(d) => match d.receive()? {
                Receive::Ready(f) => av1_frame(f),
                Receive::NeedsInput => return Ok(Receive::NeedsInput),
                Receive::Ended => return Ok(Receive::Ended),
            },
            #[cfg(target_os = "macos")]
            Frames::Hevc(d) => match d.receive() {
                Receive::Ready(f) => hevc_frame(f),
                Receive::NeedsInput => return Ok(Receive::NeedsInput),
                Receive::Ended => return Ok(Receive::Ended),
            },
        };
        if !size_allowed(raw.width, raw.height) {
            return Err(MediaError::Decode(format!(
                "a frame of {} x {} pixels is over the limit",
                raw.width, raw.height
            )));
        }
        raw.orientation = self.orientation;
        Ok(Receive::Ready(raw))
    }

    /// The color conversion of a frame of this track (ADR 0047 section 9).
    pub fn conversion(&self, frame: &RawVideoFrame) -> Conversion {
        let lines = if self.untagged_bt709 {
            frame.height.max(crate::UNTAGGED_BT709_LINES)
        } else {
            frame.height
        };
        conversion(self.colors, frame.colors, lines)
    }

    /// Converts a frame to RGBA into `image`, which must have the frame's
    /// size. The pixels are opaque, so straight and premultiplied alpha are
    /// the same.
    pub fn convert(&mut self, frame: &RawVideoFrame, image: &mut Pixmap) -> Result<(), MediaError> {
        if (image.width(), image.height()) != frame.size() {
            return Err(MediaError::Decode(
                "the image does not have the frame's size".to_owned(),
            ));
        }
        if frame.orientation.is_stored() {
            return self.convert_stored(frame, image.data_mut());
        }
        let mut stored = std::mem::take(&mut self.stored);
        stored.resize(image.data().len(), 0);
        let converted = self.convert_stored(frame, &mut stored);
        if converted.is_ok() {
            let size = (frame.width, frame.height);
            frame.orientation.turn(&stored, size, image.data_mut());
        }
        self.stored = stored;
        converted
    }

    /// Converts a frame to RGBA as it is stored.
    fn convert_stored(&mut self, frame: &RawVideoFrame, to: &mut [u8]) -> Result<(), MediaError> {
        let c = self.conversion(frame);
        let matrix = match c.matrix {
            Matrix::Bt601 => ff::YuvMatrix::Bt601,
            Matrix::Bt709 => ff::YuvMatrix::Bt709,
        };
        let stride = frame.width as usize * 4;
        let copied;
        let pixels = match &frame.pixels {
            Pixels::Ffmpeg(f) => f,
            Pixels::Av1(f) => {
                copied = f.to_ffmpeg()?;
                &copied
            }
            #[cfg(target_os = "macos")]
            Pixels::Hevc(f) => {
                copied = f.to_ffmpeg()?;
                &copied
            }
        };
        self.scaler
            .rgba(
                pixels,
                matrix,
                c.full_range,
                (frame.width, frame.height),
                to,
                stride,
            )
            .map_err(|e| MediaError::Decode(e.to_string()))
    }
}

/// A frame of FFmpeg's decoder.
fn ffmpeg_frame(frame: ff::Frame) -> Result<RawVideoFrame, MediaError> {
    let Some(info) = frame.video() else {
        return Err(MediaError::Decode(
            "the decoder gave no video frame".to_owned(),
        ));
    };
    Ok(RawVideoFrame {
        width: info.width,
        height: info.height,
        orientation: Orientation::default(),
        colors: ColorTags {
            matrix: matrix_tag(info.matrix),
            range: range_tag(info.range),
        },
        pts_us: info.pts_us,
        duration_us: info.duration_us,
        pixels: Pixels::Ffmpeg(frame),
    })
}

/// A frame of the AV1 decoder.
fn av1_frame(frame: Av1Frame) -> RawVideoFrame {
    let (width, height) = frame.size();
    RawVideoFrame {
        width,
        height,
        orientation: Orientation::default(),
        colors: frame.colors,
        pts_us: frame.pts_us,
        duration_us: frame.duration_us,
        pixels: Pixels::Av1(frame),
    }
}

/// A frame of the HEVC decoder.
#[cfg(target_os = "macos")]
fn hevc_frame(frame: HevcFrame) -> RawVideoFrame {
    let (width, height) = frame.size();
    RawVideoFrame {
        width,
        height,
        orientation: Orientation::default(),
        colors: frame.colors,
        pts_us: Some(frame.pts_us),
        duration_us: frame.duration_us,
        pixels: Pixels::Hevc(frame),
    }
}

/// Interleaved stereo samples at 48 kHz.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioChunk {
    /// The time of the first sample in microseconds.
    pub pts_us: i64,
    /// Interleaved samples, left then right.
    pub samples: Vec<f32>,
}

impl AudioChunk {
    /// Samples per channel.
    pub fn frames(&self) -> usize {
        self.samples.len() / OUTPUT_CHANNELS as usize
    }
}

/// The decoder of an audio track with its resampler to 48 kHz stereo `f32`.
/// It stays on the pipeline's demux thread.
pub struct AudioDecoder {
    decoder: ff::Decoder,
    resampler: ff::Resampler,
    stream: usize,
    /// The time of the first output sample since the last start or flush.
    anchor_us: Option<i64>,
    /// Output samples per channel since the anchor, dropped ones included.
    position: u64,
    /// Samples before this time are dropped (after a seek).
    start_us: Option<i64>,
    /// The resampler's last samples were taken after the drain.
    tail_done: bool,
}

impl AudioDecoder {
    /// A decoder over `decoder` with a new resampler to 48 kHz stereo.
    fn new(decoder: ff::Decoder, stream: usize) -> Result<AudioDecoder, MediaError> {
        let resampler = ff::Resampler::new(OUTPUT_RATE, OUTPUT_CHANNELS)
            .map_err(|e| MediaError::Decode(e.to_string()))?;
        Ok(AudioDecoder {
            decoder,
            resampler,
            stream,
            anchor_us: None,
            position: 0,
            start_us: None,
            tail_done: false,
        })
    }

    /// The stream index of the track.
    pub fn stream(&self) -> usize {
        self.stream
    }

    /// Sends a packet of the track; `Ok(false)` when the decoder is full.
    pub fn send(&mut self, packet: &Packet) -> Result<bool, MediaError> {
        send(&mut self.decoder, Some(packet))
    }

    /// Starts the drain at the end of the stream.
    pub fn finish(&mut self) -> Result<(), MediaError> {
        send(&mut self.decoder, None).map(|_| ())
    }

    /// Drops the decoder's state (after a seek); the next output starts at
    /// the time of the next decoded frame.
    pub fn flush(&mut self) {
        self.decoder.flush();
        self.anchor_us = None;
        self.position = 0;
        self.tail_done = false;
        // The resampler may hold a few samples of before the seek; they go
        // with a new resampler.
        if let Ok(r) = ff::Resampler::new(OUTPUT_RATE, OUTPUT_CHANNELS) {
            self.resampler = r;
        }
    }

    /// Drops the samples before `target_us`, also inside a frame (a seek).
    pub fn start_at(&mut self, target_us: i64) {
        self.start_us = Some(target_us);
    }

    /// `next` takes over from this decoder at a new configuration of a media
    /// source (ADR 0048 section 6): the samples before the start of a seek
    /// that this decoder has not reached yet are dropped there too.
    pub(crate) fn hand_over(&self, next: &mut AudioDecoder) {
        next.start_us = self.start_us;
    }

    /// Drops the samples before `at_us`: the start of an audio frame that the
    /// append window of a media source cut (`Frame::trim_us`, ADR 0048
    /// section 3). A later start that a seek set stays.
    pub(crate) fn trim_to(&mut self, at_us: i64) {
        if self.start_us.is_none_or(|s| s < at_us) {
            self.start_us = Some(at_us);
        }
    }

    /// The next chunk of samples.
    pub fn receive(&mut self) -> Result<Receive<AudioChunk>, MediaError> {
        loop {
            let frame = match self.decoder.receive() {
                Ok(ff::Received::Frame(f)) => f,
                Ok(ff::Received::NeedsInput) => return Ok(Receive::NeedsInput),
                Ok(ff::Received::Ended) => {
                    if !self.tail_done {
                        self.tail_done = true;
                        let mut samples = Vec::new();
                        let n = self
                            .resampler
                            .convert(None, &mut samples)
                            .map_err(|e| decode_error(&e))?;
                        if let Some(chunk) = self.take(samples, n) {
                            return Ok(Receive::Ready(chunk));
                        }
                    }
                    return Ok(Receive::Ended);
                }
                Err(e) => return Err(decode_error(&e)),
            };
            let Some(info) = frame.audio().copied() else {
                return Err(MediaError::Decode(
                    "the decoder gave no audio frame".to_owned(),
                ));
            };
            if info.channels > limits::MAX_CHANNELS {
                return Err(MediaError::Decode(format!(
                    "a frame with {} channels is over the limit",
                    info.channels
                )));
            }
            let rates = limits::MIN_SAMPLE_RATE..=limits::MAX_SAMPLE_RATE;
            if !rates.contains(&info.sample_rate) {
                return Err(MediaError::Decode(format!(
                    "a frame with the sample rate {} Hz is outside the limits",
                    info.sample_rate
                )));
            }
            if self.anchor_us.is_none() {
                self.anchor_us = Some(info.pts_us.unwrap_or(0));
                self.position = 0;
            }
            let mut samples = Vec::new();
            let n = self
                .resampler
                .convert(Some(&frame), &mut samples)
                .map_err(|e| decode_error(&e))?;
            if let Some(chunk) = self.take(samples, n) {
                return Ok(Receive::Ready(chunk));
            }
        }
    }

    /// Makes a chunk of `n` samples per channel, without the samples before
    /// the start time; `None` when nothing is left.
    fn take(&mut self, mut samples: Vec<f32>, n: usize) -> Option<AudioChunk> {
        let anchor = self.anchor_us?;
        let first = self.position;
        self.position = self.position.saturating_add(n as u64);
        let mut skip = 0;
        if let Some(start) = self.start_us {
            let start_pos = us_to_frames(start.saturating_sub(anchor));
            if self.position <= start_pos {
                return None;
            }
            skip = start_pos.saturating_sub(first);
            self.start_us = None;
        }
        let skip_values = usize::try_from(skip)
            .unwrap_or(usize::MAX)
            .saturating_mul(OUTPUT_CHANNELS as usize)
            .min(samples.len());
        samples.drain(..skip_values);
        if samples.is_empty() {
            return None;
        }
        Some(AudioChunk {
            pts_us: anchor.saturating_add(frames_to_us(first + skip)),
            samples,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::MemorySource;
    use crate::mse::TrackKind;
    use crate::mse::tests::build::{append_bytes, core_for, stream_bytes as mse_file, stream_core};

    /// The coded frames of `stream`'s init segment and segments 0 to 3, as
    /// the track buffers hold them, in decode order.
    fn track_frames(stream: &str, kind: TrackKind) -> (Arc<mse::TrackConfig>, Vec<mse::Frame>) {
        let core = stream_core(stream, 4);
        let store = core.store().lock().expect("lock");
        let track = match kind {
            TrackKind::Video => store.video.as_ref(),
            TrackKind::Audio => store.audio.as_ref(),
        }
        .expect("the track");
        let id = track.current_config().expect("a configuration");
        let config = Arc::clone(track.config(id).expect("the configuration"));
        (config, track.frames().cloned().collect())
    }

    /// The init segment and the segments as one file, for the demuxer.
    fn demux_of(stream: &str) -> Demux {
        let mut bytes = mse_file(&format!("{stream}-init.mp4"));
        for i in 0..4 {
            bytes.extend(mse_file(&format!("{stream}-{i}.m4s")));
        }
        Demux::open(Box::new(MemorySource::new(bytes))).expect("opens")
    }

    /// Takes the frames that `decoder` has: each one's time and its pixels.
    fn take_frames(decoder: &mut VideoDecoder, out: &mut Vec<(Option<i64>, Vec<u8>)>) {
        while let Receive::Ready(raw) = decoder.receive().expect("decodes") {
            let (w, h) = raw.size();
            let mut image = Pixmap::new(w, h).expect("an image");
            decoder.convert(&raw, &mut image).expect("converts");
            out.push((raw.pts_us(), image.data().to_vec()));
        }
    }

    /// Decodes `packets` to the end with `decoder`, with the conversion of
    /// the demuxer path (BT.601 for the untagged test streams).
    fn decode_video(decoder: &mut VideoDecoder, packets: &[Packet]) -> Vec<(Option<i64>, Vec<u8>)> {
        decoder.untagged_bt709 = false;
        let mut out = Vec::new();
        for (i, p) in packets.iter().enumerate() {
            while !decoder
                .send(p)
                .unwrap_or_else(|e| panic!("packet {i} of {}: {e}", packets.len()))
            {
                take_frames(decoder, &mut out);
            }
            take_frames(decoder, &mut out);
        }
        decoder.finish().expect("drains");
        take_frames(decoder, &mut out);
        out
    }

    /// The chunks of samples of `packets`.
    fn decode_audio(decoder: &mut AudioDecoder, packets: &[Packet]) -> Vec<AudioChunk> {
        let mut out = Vec::new();
        for (i, p) in packets.iter().enumerate() {
            let sent = decoder
                .send(p)
                .unwrap_or_else(|e| panic!("packet {i} of {}: {e}", packets.len()));
            assert!(sent);
            while let Receive::Ready(chunk) = decoder.receive().expect("decodes") {
                out.push(chunk);
            }
        }
        out
    }

    /// The time of a configuration change at 720p and at 2160p (Mux's
    /// renditions in the local fixture `fixtures/js/videojs-player`, not
    /// committed; skipped without it): the open of a decoder from the
    /// configuration bytes (the threads of the size) and the packets up to
    /// its first frame. ADR 0048 section 6 measured 6 to 8 ms at 720p and 63
    /// ms at 2160p in the spike; the queue of decoded frames (250 ms at 24
    /// fps) covers it. Prints the numbers.
    #[test]
    fn the_time_of_a_configuration_change() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/js/videojs-player/files");
        for (name, init, segment) in [
            ("720p", "62ba3335e2be955d.bin", "b46a30cb61189065.bin"),
            ("2160p", "4caeaec652f3f28a.bin", "0612d2279ec887d9.bin"),
        ] {
            let (Ok(init), Ok(segment)) = (
                std::fs::read(dir.join(init)),
                std::fs::read(dir.join(segment)),
            ) else {
                eprintln!("skipped: the local fixture fixtures/js/videojs-player is not there");
                return;
            };
            let mut core = core_for("v");
            for bytes in [init, segment] {
                append_bytes(&mut core, &bytes);
            }
            let store = core.store().lock().expect("lock");
            let track = store.video.as_ref().expect("the track");
            let config = Arc::clone(
                track
                    .config(track.current_config().expect("a configuration"))
                    .expect("the configuration"),
            );
            let packets: Vec<Packet> = track
                .frames()
                .take(64)
                .map(|f| Packet::from_frame(f).expect("a packet"))
                .collect();
            drop(store);
            let started = std::time::Instant::now();
            let mut decoder = VideoDecoder::from_config(&config).expect("opens");
            let opened = started.elapsed();
            let mut sent = 0;
            let first = 'first: {
                for p in &packets {
                    while !decoder.send(p).expect("decodes") {
                        if let Receive::Ready(raw) = decoder.receive().expect("decodes") {
                            break 'first Some(raw);
                        }
                    }
                    sent += 1;
                    if let Receive::Ready(raw) = decoder.receive().expect("decodes") {
                        break 'first Some(raw);
                    }
                }
                None
            };
            let raw = first.expect("a frame");
            eprintln!(
                "a configuration change to {name}: open {opened:?}, first frame ({:?}) after {sent} packets in {:?}",
                raw.size(),
                started.elapsed()
            );
        }
    }

    /// The decoders that the packet feed makes from the configuration bytes
    /// of the init segments (`swb_decoder_open_config`, ADR 0048 section 6),
    /// with packets made from the coded frames of the track buffers
    /// (`swb_packet_new`), give the frames (times and pixels) and the
    /// samples of the demuxer path for the test streams.
    #[test]
    fn decoders_from_configuration_give_the_frames_of_the_demuxer() {
        for stream in ["v", "vb", "av"] {
            let (config, frames) = track_frames(stream, TrackKind::Video);
            let packets: Vec<Packet> = frames
                .iter()
                .map(|f| Packet::from_frame(f).expect("a packet"))
                .collect();
            let fed = decode_video(
                &mut VideoDecoder::from_config(&config).expect("opens"),
                &packets,
            );
            let mut demux = demux_of(stream);
            demux.select(true, false).expect("selects");
            let mut decoder = demux.video_decoder().expect("opens").expect("video");
            let mut demuxed = Vec::new();
            // The packets of the video stream (the demuxer of a fragmented
            // file gives an audio packet of `av` although it discards the
            // stream; the pipeline routes by stream, as here).
            while let Some(p) = demux.read().expect("reads") {
                if p.stream() == decoder.stream() {
                    demuxed.push(p);
                }
            }
            let reference = decode_video(&mut decoder, &demuxed);
            assert_eq!(fed.len(), 100, "{stream}");
            assert!(fed == reference, "{stream}: the frames differ");
        }
        for stream in ["a", "av"] {
            let (config, frames) = track_frames(stream, TrackKind::Audio);
            let packets: Vec<Packet> = frames
                .iter()
                .map(|f| Packet::from_frame(f).expect("a packet"))
                .collect();
            let fed = decode_audio(
                &mut AudioDecoder::from_config(&config).expect("opens"),
                &packets,
            );
            let mut demux = demux_of(stream);
            demux.select(false, true).expect("selects");
            let mut decoder = demux.audio_decoder().expect("opens").expect("audio");
            let mut demuxed = Vec::new();
            while let Some(p) = demux.read().expect("reads") {
                if p.stream() == decoder.stream() {
                    demuxed.push(p);
                }
            }
            let reference = decode_audio(&mut decoder, &demuxed);
            assert!(!fed.is_empty(), "{stream}");
            assert!(fed == reference, "{stream}: the samples differ");
        }
    }
}
