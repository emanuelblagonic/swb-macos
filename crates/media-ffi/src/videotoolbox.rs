//! Safe Rust types over `csrc/videotoolbox.c` (ADR 0209): HEVC video through
//! the decoders of macOS.
//!
//! The rules of the crate hold (ADR 0047 section 4): one [`Session`] owns the
//! C object of a decoder and one [`Image`] that of a picture; `Drop` frees
//! them. The C side checks sizes and copies: it keeps no pointer that it got.

use std::ffi::c_int;
use std::ptr::{self, NonNull};
use std::time::Duration;

use crate::ffmpeg::Chroma;

mod sys {
    use std::ffi::c_int;

    #[repr(C)]
    pub(super) struct Opaque {
        _p: [u8; 0],
    }

    /// `SwbVtImageInfo`.
    #[repr(C)]
    #[derive(Default)]
    pub(super) struct ImageInfo {
        pub(super) width: c_int,
        pub(super) height: c_int,
        pub(super) chroma: c_int,
        pub(super) full_range: c_int,
        pub(super) matrix: c_int,
    }

    pub(super) const OK: c_int = 0;
    pub(super) const INVALID: c_int = 1;
    pub(super) const MEMORY: c_int = 2;
    pub(super) const LOST: c_int = 3;
    pub(super) const FORMAT: c_int = 4;
    pub(super) const STUCK: c_int = 5;

    pub(super) const HALF: c_int = 0;
    pub(super) const HALF_WIDTH: c_int = 1;
    pub(super) const FULL: c_int = 2;

    unsafe extern "C" {
        pub(super) fn swb_vt_open(
            sets: *const *const u8,
            sizes: *const usize,
            count: usize,
            length_size: c_int,
            chroma: c_int,
            bits: c_int,
            out: *mut *mut Opaque,
        ) -> c_int;
        pub(super) fn swb_vt_update(
            v: *mut Opaque,
            sets: *const *const u8,
            sizes: *const usize,
            count: usize,
            length_size: c_int,
        ) -> c_int;
        pub(super) fn swb_vt_decode(
            v: *mut Opaque,
            data: *const u8,
            size: usize,
            timeout_ms: c_int,
            out: *mut *mut Opaque,
        ) -> c_int;
        pub(super) fn swb_vt_close(v: *mut Opaque);
        pub(super) fn swb_vt_image_info(image: *const Opaque, out: *mut ImageInfo) -> c_int;
        pub(super) fn swb_vt_image_copy(
            image: *const Opaque,
            component: c_int,
            dst: *mut u8,
            len: usize,
        ) -> c_int;
        pub(super) fn swb_vt_image_free(image: *mut Opaque);
    }
}

/// Why a call failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// The system ended the session (the decoder failed, the Mac slept): a
    /// new session goes on at the next key frame.
    #[error("the decoder of the system is gone")]
    Lost,
    /// No answer in time (a damaged stream): the session is of no use any
    /// more. Also for a new session while four such ones run on.
    #[error("the decoder of the system does not answer")]
    Stuck,
    /// The arguments, the memory or a picture in another format.
    #[error("the decoder of the system: {0}")]
    Local(&'static str),
    /// Another error of the system (its `OSStatus`).
    #[error("the decoder of the system failed ({0})")]
    System(i32),
}

fn error(code: c_int) -> Error {
    match code {
        sys::LOST => Error::Lost,
        sys::STUCK => Error::Stuck,
        sys::INVALID => Error::Local("invalid arguments"),
        sys::MEMORY => Error::Local("no memory"),
        sys::FORMAT => Error::Local("an unknown format of pictures"),
        code => Error::System(code),
    }
}

/// The starts and the lengths of parameter sets for the C side.
fn parts(sets: &[&[u8]]) -> Result<(Vec<*const u8>, Vec<usize>), Error> {
    if sets.iter().any(|s| s.is_empty()) {
        return Err(error(sys::INVALID));
    }
    let starts = sets.iter().map(|s| s.as_ptr()).collect();
    Ok((starts, sets.iter().map(|s| s.len()).collect()))
}

/// A decoder of the system for one stream.
#[derive(Debug)]
pub struct Session {
    raw: NonNull<sys::Opaque>,
}

// SAFETY: a session has no ties to the thread that made it; `&mut self` lets
// one thread use it at a time.
unsafe impl Send for Session {}

impl Session {
    /// A decoder for the parameter sets `sets` (VPS, SPS and PPS without
    /// start codes or lengths). Its samples have a length of `length_size`
    /// bytes (1, 2 or 4) before each NAL unit; `chroma` and `bits` (8 or 10)
    /// are those of the SPS.
    pub fn open(
        sets: &[&[u8]],
        length_size: u8,
        chroma: Chroma,
        bits: u32,
    ) -> Result<Session, Error> {
        let chroma = match chroma {
            Chroma::Half => sys::HALF,
            Chroma::HalfWidth => sys::HALF_WIDTH,
            Chroma::Full => sys::FULL,
            Chroma::None | Chroma::Rgb => return Err(Error::Local("no such chroma")),
        };
        let (data, sizes) = parts(sets)?;
        let mut out = ptr::null_mut();
        // SAFETY: `data` and `sizes` have `sets.len()` entries, each with the
        // start and the length of a slice; the C side copies them before it
        // returns.
        let r = unsafe {
            sys::swb_vt_open(
                data.as_ptr(),
                sizes.as_ptr(),
                sets.len(),
                c_int::from(length_size),
                chroma,
                c_int::try_from(bits).unwrap_or(0),
                &raw mut out,
            )
        };
        match NonNull::new(out) {
            Some(raw) if r == sys::OK => Ok(Session { raw }),
            _ => Err(error(r)),
        }
    }

    /// New parameter sets for the samples from now on; the decoded pictures
    /// stay, so the next sample need not be an access point. An error: the
    /// session cannot take them, and nothing changed.
    pub fn update(&mut self, sets: &[&[u8]], length_size: u8) -> Result<(), Error> {
        let (data, sizes) = parts(sets)?;
        // SAFETY: the handle is live and used by this thread only; `data` and
        // `sizes` have `sets.len()` entries, each with the start and the
        // length of a slice, and the C side copies them before it returns.
        let r = unsafe {
            sys::swb_vt_update(
                self.raw.as_ptr(),
                data.as_ptr(),
                sizes.as_ptr(),
                sets.len(),
                c_int::from(length_size),
            )
        };
        if r == sys::OK { Ok(()) } else { Err(error(r)) }
    }

    /// Decodes one sample and waits for its picture, for `timeout` at most.
    /// `None`: the decoder gives no picture for it.
    pub fn decode(&mut self, sample: &[u8], timeout: Duration) -> Result<Option<Image>, Error> {
        if sample.is_empty() {
            return Err(error(sys::INVALID));
        }
        let mut out = ptr::null_mut();
        // SAFETY: the handle is live and used by this thread only; the C side
        // copies the bytes of `sample` before it returns.
        let r = unsafe {
            sys::swb_vt_decode(
                self.raw.as_ptr(),
                sample.as_ptr(),
                sample.len(),
                c_int::try_from(timeout.as_millis()).unwrap_or(c_int::MAX),
                &raw mut out,
            )
        };
        if r != sys::OK {
            return Err(error(r));
        }
        NonNull::new(out).map(Image::new).transpose()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: the handle is live, and this is its only owner.
        unsafe { sys::swb_vt_close(self.raw.as_ptr()) }
    }
}

/// What a picture is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageInfo {
    /// Pixels in a row.
    pub width: u32,
    /// Rows.
    pub height: u32,
    /// The subsampling.
    pub chroma: Chroma,
    /// The samples have the full range.
    pub full_range: bool,
    /// The matrix code of ISO/IEC 23091-2 (2: unspecified).
    pub matrix: u16,
}

/// A decoded picture, in the memory of the decoder.
#[derive(Debug)]
pub struct Image {
    raw: NonNull<sys::Opaque>,
    info: ImageInfo,
}

// SAFETY: a pixel buffer has no ties to a thread; `Image` is not `Sync`.
unsafe impl Send for Image {}

impl Image {
    fn new(raw: NonNull<sys::Opaque>) -> Result<Image, Error> {
        // The owner first: it frees the handle on every way out.
        let mut image = Image {
            raw,
            info: ImageInfo {
                width: 0,
                height: 0,
                chroma: Chroma::Half,
                full_range: false,
                matrix: 2,
            },
        };
        let mut info = sys::ImageInfo::default();
        // SAFETY: the handle is live; `info` is a valid place for the result.
        let r = unsafe { sys::swb_vt_image_info(raw.as_ptr(), &raw mut info) };
        if r != sys::OK {
            return Err(error(r));
        }
        let size = |v: c_int| u32::try_from(v).map_err(|_| error(sys::FORMAT));
        image.info = ImageInfo {
            width: size(info.width)?,
            height: size(info.height)?,
            chroma: match info.chroma {
                sys::HALF_WIDTH => Chroma::HalfWidth,
                sys::FULL => Chroma::Full,
                _ => Chroma::Half,
            },
            full_range: info.full_range != 0,
            matrix: u16::try_from(info.matrix).unwrap_or(2),
        };
        Ok(image)
    }

    /// What the picture is.
    pub fn info(&self) -> &ImageInfo {
        &self.info
    }

    /// The planes Y, Cb and Cr with their strides, one byte for each sample
    /// (10 bits are rounded to 8).
    pub fn planes(&self) -> Result<[(Vec<u8>, usize); 3], Error> {
        Ok([self.plane(0)?, self.plane(1)?, self.plane(2)?])
    }

    fn plane(&self, component: c_int) -> Result<(Vec<u8>, usize), Error> {
        let halved = |v: u32, half: bool| if half { v.div_ceil(2) } else { v } as usize;
        let chroma = component > 0;
        let half_width = chroma && self.info.chroma != Chroma::Full;
        let half_height = chroma && self.info.chroma == Chroma::Half;
        let stride = halved(self.info.width, half_width);
        let mut data = vec![0; stride * halved(self.info.height, half_height)];
        // SAFETY: the handle is live; `data` has `data.len()` writable bytes,
        // and the C side checks that the plane fits into them.
        let r = unsafe {
            sys::swb_vt_image_copy(self.raw.as_ptr(), component, data.as_mut_ptr(), data.len())
        };
        if r == sys::OK {
            Ok((data, stride))
        } else {
            Err(error(r))
        }
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        // SAFETY: the handle is live, and this is its only owner.
        unsafe { sys::swb_vt_image_free(self.raw.as_ptr()) }
    }
}
