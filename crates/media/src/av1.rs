//! AV1 video (ADR 0207): the decoder `re_rav1d`, the Rust port of dav1d
//! that also decodes AVIF images (ADR 0055), behind the shape of the FFmpeg
//! decoders: packets in, frames in presentation order out.
//!
//! The FFmpeg build of ADR 0047 has the demuxers but no AV1 decoder. A
//! picture stays in the decoder's planes until it is painted: a frame that
//! comes too late, or before the target of a seek, is never copied.
//!
//! Empty data never reaches the port: it stops the process for that (ADR
//! 0055 section 1). A panic in its checks before and after the decode is an
//! error here ([`guarded`]). A panic inside of the decode itself would end the
//! process or, on a thread of the decoder, leave its caller waiting: the port
//! has the interface of a C library, which panics do not cross. No damaged
//! file has done that so far (ADR 0207 section 5).

use std::panic::{AssertUnwindSafe, catch_unwind};

use re_rav1d::dav1d::{
    Decoder, Error, Picture, PixelLayout, PlanarImageComponent, Settings, pixel,
};
use swb_media_ffi::ffmpeg as ff;

use crate::decode::Receive;
use crate::info::{ColorTags, RangeTag};
use crate::{MediaError, limits};

/// The matrix code for "unspecified" (ISO/IEC 23091-2).
const UNSPECIFIED: u16 = 2;

/// The offset that marks the data of a packet whose frames are not shown. The
/// port hands the offset of the data on to the picture; it means nothing to it.
const DISCARD: i64 = 1;

/// The decoder of an AV1 track.
pub(crate) struct Av1Decoder {
    decoder: Decoder,
    /// The decoder has not taken all data of the last packet.
    pending: bool,
    /// A packet came after the last question for a picture. A second
    /// question without new data waits for the frames that the threads
    /// decode, one by one: the frame threads would never overlap.
    fresh: bool,
    /// The stream ended: `receive` gives what is left.
    draining: bool,
}

impl Av1Decoder {
    /// A decoder with `threads` threads (at least 1).
    pub(crate) fn new(threads: u32) -> Result<Av1Decoder, MediaError> {
        let mut settings = Settings::new();
        settings.set_n_threads(threads.max(1));
        // One picture per packet: the highest layer.
        settings.set_all_layers(false);
        settings.set_frame_size_limit(u32::try_from(limits::MAX_PIXELS).unwrap_or(u32::MAX));
        let decoder = guarded(|| Decoder::with_settings(&settings))?
            .map_err(|e| MediaError::Unsupported(format!("video decoder: {e}")))?;
        Ok(Av1Decoder {
            decoder,
            pending: false,
            fresh: false,
            draining: false,
        })
    }

    /// Sends the data of a packet; `Ok(false)` when the decoder is full
    /// (receive frames first).
    pub(crate) fn send(&mut self, data: &[u8], info: &ff::PacketInfo) -> Result<bool, MediaError> {
        self.draining = false;
        if self.pending {
            self.send_pending()?;
            if self.pending {
                self.fresh = true;
                return Ok(false);
            }
        }
        if data.is_empty() {
            return Ok(true);
        }
        let data = data.to_vec();
        let offset = Some(if info.discard { DISCARD } else { 0 });
        let (time, duration) = (info.pts_us, info.duration_us);
        let sent = guarded(|| self.decoder.send_data(data, offset, time, duration))?;
        self.fresh = true;
        self.pending = taken(sent)?;
        Ok(true)
    }

    fn send_pending(&mut self) -> Result<(), MediaError> {
        let sent = guarded(|| self.decoder.send_pending_data())?;
        self.pending = taken(sent)?;
        Ok(())
    }

    /// No more packets: `receive` gives the delayed frames, then `Ended`.
    pub(crate) fn finish(&mut self) {
        self.draining = true;
    }

    /// Drops the state and the buffered frames (after a seek).
    pub(crate) fn flush(&mut self) {
        if let Err(e) = guarded(|| self.decoder.flush()) {
            log::debug!("media: {e}");
        }
        self.pending = false;
        self.fresh = false;
        self.draining = false;
    }

    /// The next frame in presentation order.
    pub(crate) fn receive(&mut self) -> Result<Receive<Av1Frame>, MediaError> {
        loop {
            if !self.fresh && !self.pending && !self.draining {
                return Ok(Receive::NeedsInput);
            }
            let first = std::mem::take(&mut self.fresh);
            match guarded(|| self.decoder.get_picture())? {
                Ok(picture) if picture.offset() == DISCARD => {}
                Ok(picture) => return Ok(Receive::Ready(Av1Frame::new(picture)?)),
                Err(Error::Again) if self.pending => {
                    self.send_pending()?;
                    if self.pending {
                        // Neither takes data nor gives a picture.
                        return Err(MediaError::Decode("the AV1 decoder is stuck".to_owned()));
                    }
                    self.fresh = true;
                }
                // The first question after new data does not wait for the
                // frames that the threads decode; the second one does.
                Err(Error::Again) if self.draining && first => {}
                Err(Error::Again) if self.draining => return Ok(Receive::Ended),
                Err(Error::Again) => return Ok(Receive::NeedsInput),
                Err(e) => return Err(MediaError::Decode(format!("AV1: {e}"))),
            }
        }
    }
}

/// Whether data is left after a call that sends it.
fn taken(sent: Result<(), Error>) -> Result<bool, MediaError> {
    match sent {
        Ok(()) => Ok(false),
        Err(Error::Again) => Ok(true),
        Err(e) => Err(MediaError::Decode(format!("AV1: {e}"))),
    }
}

/// Runs a call of the port; a panic in the part with a Rust interface is an
/// error.
fn guarded<T>(call: impl FnOnce() -> T) -> Result<T, MediaError> {
    catch_unwind(AssertUnwindSafe(call))
        .map_err(|_| MediaError::Decode("the AV1 decoder panicked".to_owned()))
}

/// A decoded picture in the planes of the decoder.
pub(crate) struct Av1Frame {
    picture: Picture,
    /// The matrix code of the sequence header (ISO/IEC 23091-2).
    pub(crate) matrix: u16,
    pub(crate) colors: ColorTags,
    pub(crate) pts_us: Option<i64>,
    pub(crate) duration_us: Option<i64>,
}

impl Av1Frame {
    fn new(picture: Picture) -> Result<Av1Frame, MediaError> {
        // The port has `unreachable!` for the reserved matrix code 3, which its
        // parser accepts: such a file plays as one without a tag.
        let matrix = guarded(|| picture.matrix_coefficients() as u16).unwrap_or(UNSPECIFIED);
        let range = guarded(|| picture.color_range())?;
        Ok(Av1Frame {
            matrix,
            colors: ColorTags {
                matrix: crate::decode::matrix_of_code(matrix),
                range: match range {
                    pixel::YUVRange::Full => RangeTag::Full,
                    pixel::YUVRange::Limited => RangeTag::Limited,
                },
            },
            pts_us: picture.timestamp(),
            duration_us: Some(picture.duration()).filter(|d| *d > 0),
            picture,
        })
    }

    /// The width and height in pixels.
    pub(crate) fn size(&self) -> (u32, u32) {
        (self.picture.width(), self.picture.height())
    }

    /// The picture as a frame that the scaler takes.
    pub(crate) fn to_ffmpeg(&self) -> Result<ff::Frame, MediaError> {
        let chroma = match self.picture.pixel_layout() {
            PixelLayout::I400 => ff::Chroma::None,
            PixelLayout::I420 => ff::Chroma::Half,
            PixelLayout::I422 => ff::Chroma::HalfWidth,
            PixelLayout::I444 if self.matrix == 0 => ff::Chroma::Rgb,
            PixelLayout::I444 => ff::Chroma::Full,
        };
        let count = if chroma == ff::Chroma::None { 1 } else { 3 };
        let planes: Vec<_> = [
            PlanarImageComponent::Y,
            PlanarImageComponent::U,
            PlanarImageComponent::V,
        ]
        .into_iter()
        .take(count)
        .map(|c| (self.picture.plane(c), self.picture.stride(c) as usize))
        .collect();
        let planes: Vec<(&[u8], usize)> = planes.iter().map(|(p, s)| (&**p, *s)).collect();
        let layout = ff::PlaneLayout {
            width: self.picture.width(),
            height: self.picture.height(),
            chroma,
            bits: u32::try_from(self.picture.bit_depth()).unwrap_or(0),
        };
        ff::Frame::from_planes(&layout, &planes).map_err(|e| MediaError::Decode(e.to_string()))
    }
}
