//! Animated images: GIF, WebP and APNG (ADR 0056).
//!
//! [`Animation::probe`] scans the container of an image file for its frame delays and its loop
//! count, without decoding any pixels, and returns an [`Animation`] if the file has more than one
//! frame. [`Timing`] answers which frame shows at a time. [`Animation::frame`] decodes the
//! frames in order with the decoders of the `image` crate and keeps only the frame that it
//! decoded last: the memory of an animation does not grow with its frame count. A frame that
//! lies before the decoder is reached by decoding again from the start.
//!
//! - GIF 89a: <https://www.w3.org/Graphics/GIF/spec-gif89a.txt> (graphic control extension,
//!   section 23; application extension NETSCAPE2.0 for the loop count).
//! - WebP container: <https://developers.google.com/speed/webp/docs/riff_container> (`ANIM`,
//!   `ANMF`).
//! - APNG: <https://wiki.mozilla.org/APNG_Specification> (`acTL`, `fcTL`).
//!
//! Delays follow Chromium 148 (measured, docs/testing.md "Animated images"): a frame that lasts
//! 10 ms or less lasts 100 ms. A GIF with a loop count `n` plays `n + 1` times (0: for ever),
//! a GIF without the extension once; APNG `num_plays` and WebP loop counts are the number of
//! plays (0: for ever). After the last play the last frame stays.

use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use image::metadata::Orientation;
use image::{AnimationDecoder, ImageDecoder};
use tiny_skia::{IntSize, Pixmap};

use crate::image::premultiply;

/// The largest canvas (pixels) of an image that animates. An animation holds up to four
/// buffers of the canvas, and a frame decodes on the page's thread (ADR 0056 section 4); a
/// larger image shows its first frame only.
pub(crate) const MAX_ANIMATED_PIXELS: u64 = 4 * 1024 * 1024;

/// The least work (units) of one frame: a frame of a tiny canvas still costs its fixed
/// overhead. The work of a frame is its canvas in pixels, but at least this.
const MIN_FRAME_WORK: u64 = 4096;

/// The most work (frames x [`Animation::frame_work`]) of one play of an animation that
/// animates: an animation over it shows its first frame only, so that one play (the most that
/// any frame needs to be reached) costs about 3 s (ADR 0056 section 5).
pub(crate) const MAX_PLAY_WORK: u64 = 1 << 30;

/// The canvas-size buffers that the decoder of each format and swb hold at the peak of a frame
/// (read in the `image` crate 0.25.10, ADR 0056 section 2): the GIF decoder keeps the canvas
/// that is not disposed, and makes a frame buffer and a composite buffer; the WebP decoder keeps
/// the canvas and makes the frame and the output buffer; the APNG decoder keeps `current` and
/// `previous`, and copies `current` for the output. swb keeps the pixmap of the current frame,
/// which lives until the next one replaces it: one more in each.
const GIF_BUFFERS: usize = 4;
const WEBP_BUFFERS: usize = 4;
const APNG_BUFFERS: usize = 4;

/// The most frames of an animation; the frames after them are not played.
const MAX_FRAMES: usize = 65_536;

/// The delay (ms) that a frame of 10 ms or less gets.
const MIN_DELAY_MS: u32 = 100;

/// How many times an animation plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plays {
    /// For ever.
    Infinite,
    /// This many times (at least 1).
    Times(u32),
}

/// The frame delays and the loop count of an animation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timing {
    /// The end of each frame within one play, in ms from its start (increasing).
    ends: Vec<u64>,
    plays: Plays,
}

/// The frame that shows at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    /// The index of the frame.
    pub index: usize,
    /// The time (ms from the start of the animation) at which the next frame shows; `None` if
    /// this frame is the last of the last play and stays for ever.
    pub next_change: Option<u64>,
}

impl Timing {
    /// The timing of frames that last `delays_ms` (each at least 1), played `plays` times.
    /// `None` for fewer than two frames.
    pub fn new(delays_ms: &[u32], plays: Plays) -> Option<Timing> {
        if delays_ms.len() < 2 {
            return None;
        }
        let mut total = 0u64;
        let ends = delays_ms
            .iter()
            .map(|&d| {
                total += u64::from(d.max(1));
                total
            })
            .collect();
        Some(Timing { ends, plays })
    }

    /// The number of frames.
    pub fn frames(&self) -> usize {
        self.ends.len()
    }

    /// The length of one play in ms.
    pub fn play_ms(&self) -> u64 {
        self.ends.last().copied().unwrap_or(0)
    }

    /// The frame that shows `elapsed_ms` after the start of the animation.
    pub fn at(&self, elapsed_ms: u64) -> Position {
        let play = self.play_ms().max(1);
        let last = self.ends.len().saturating_sub(1);
        let (within, base) = match self.plays {
            Plays::Infinite => (elapsed_ms % play, elapsed_ms - elapsed_ms % play),
            Plays::Times(n) => {
                if elapsed_ms / play >= u64::from(n) {
                    return Position {
                        index: last,
                        next_change: None,
                    };
                }
                (elapsed_ms % play, elapsed_ms - elapsed_ms % play)
            }
        };
        let index = self.ends.partition_point(|&end| end <= within).min(last);
        let end = self.ends.get(index).copied().unwrap_or(play);
        let is_final = matches!(self.plays, Plays::Times(n) if base / play + 1 >= u64::from(n))
            && index == last;
        Position {
            index,
            next_change: (!is_final).then(|| base.saturating_add(end)),
        }
    }
}

/// The orientation in the Exif data of `data`.
fn orientation_of(data: &[u8]) -> Orientation {
    crate::image::raster_decoder(data)
        .ok()
        .and_then(|(_, mut decoder)| decoder.orientation().ok())
        .unwrap_or(Orientation::NoTransforms)
}

/// The format of an animated file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Gif,
    Webp,
    Apng,
}

/// An animated image: its file, its timing and the decoder that produces its frames in order.
pub struct Animation {
    data: Arc<[u8]>,
    format: Format,
    width: u32,
    height: u32,
    /// How the Exif data turns each frame, as it turns a still image.
    orientation: Orientation,
    timing: Timing,
    /// The decoder, after it produced `next` frames; `None` before the first and after an end.
    frames: Option<image::Frames<'static>>,
    next: usize,
    /// The frame decoded last and its index.
    current: Option<(usize, Arc<Pixmap>)>,
    /// A frame failed to decode: the animation stays at its last frame.
    failed: bool,
}

impl std::fmt::Debug for Animation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Animation")
            .field("format", &self.format)
            .field("size", &(self.width, self.height))
            .field("timing", &self.timing)
            .field("next", &self.next)
            .field("failed", &self.failed)
            .finish_non_exhaustive()
    }
}

impl Animation {
    /// The animation in `data` (a GIF, WebP or APNG file), if it has more than one frame and a
    /// canvas of at most [`MAX_ANIMATED_PIXELS`]. Reads the headers of the frames only; the
    /// data is copied if there is an animation.
    pub fn probe(data: &[u8]) -> Option<Animation> {
        let (format, scan) = if data.starts_with(b"GIF8") {
            (Format::Gif, scan_gif(data)?)
        } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
            (Format::Webp, scan_webp(data)?)
        } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            (Format::Apng, scan_apng(data)?)
        } else {
            return None;
        };
        if scan.width == 0
            || scan.height == 0
            || u64::from(scan.width) * u64::from(scan.height) > MAX_ANIMATED_PIXELS
        {
            return None;
        }
        let delays: Vec<u32> = scan.delays_ms.iter().map(|&d| adjust_delay(d)).collect();
        let timing = Timing::new(&delays, scan.plays)?;
        let play_work = timing.frames() as u64 * frame_work(scan.width, scan.height);
        if play_work > MAX_PLAY_WORK {
            log::warn!(
                "animated image: one play is {play_work} units of work, over {MAX_PLAY_WORK}: shows its first frame only"
            );
            return None;
        }
        Some(Animation {
            data: data.into(),
            format,
            width: scan.width,
            height: scan.height,
            orientation: orientation_of(data),
            timing,
            frames: None,
            next: 0,
            current: None,
            failed: false,
        })
    }

    /// The size of the frames in px: the canvas of the file, turned as its Exif data says.
    pub fn size(&self) -> (u32, u32) {
        if self.is_turned() {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }

    /// True if the Exif data swaps the width and the height.
    fn is_turned(&self) -> bool {
        matches!(
            self.orientation,
            Orientation::Rotate90
                | Orientation::Rotate270
                | Orientation::Rotate90FlipH
                | Orientation::Rotate270FlipH
        )
    }

    /// The frame delays and the loop count.
    pub fn timing(&self) -> &Timing {
        &self.timing
    }

    /// The memory that the animation can hold besides its file, in bytes: the canvas-size
    /// buffers of the decoder of its format and the current frame ([`GIF_BUFFERS`]).
    pub fn memory(&self) -> usize {
        let buffers = match self.format {
            Format::Gif => GIF_BUFFERS,
            Format::Webp => WEBP_BUFFERS,
            Format::Apng => APNG_BUFFERS,
        };
        // A quarter turn copies the frame.
        let buffers = buffers + usize::from(self.is_turned());
        (self.width as usize) * (self.height as usize) * 4 * buffers
    }

    /// The work of decoding one frame (units): the canvas in pixels, at least
    /// [`MIN_FRAME_WORK`].
    pub fn frame_work(&self) -> u64 {
        frame_work(self.width, self.height)
    }

    /// True after a frame failed to decode: the animation does not advance.
    pub fn failed(&self) -> bool {
        self.failed
    }

    /// The frame `index`, or an earlier one if decoding up to it would take more than `budget`
    /// units of work ([`Animation::frame_work`] for each frame decoded; at least one frame is
    /// decoded). Returns
    /// its index and pixels; `None` if no frame can be decoded. `budget` is reduced by the
    /// work done.
    pub fn frame(&mut self, index: usize, budget: &mut u64) -> Option<(usize, Arc<Pixmap>)> {
        let index = index.min(self.timing.frames().saturating_sub(1));
        if let Some((at, pixmap)) = &self.current
            && *at == index
        {
            return Some((*at, Arc::clone(pixmap)));
        }
        if self.failed {
            return self.current.clone();
        }
        // A frame before the one that the decoder is at needs a new decoder.
        if index < self.next || (self.frames.is_none() && self.next > 0) {
            self.frames = None;
            self.next = 0;
        }
        if self.frames.is_none() {
            self.frames = self.open();
            if self.frames.is_none() {
                self.failed = true;
                return self.current.clone();
            }
        }
        let cost = self.frame_work();
        let mut last = None;
        while self.next <= index {
            let Some(frames) = self.frames.as_mut() else {
                break;
            };
            // A decoder that panics on damaged data ends the animation: the page goes on.
            let next = match catch_unwind(AssertUnwindSafe(|| frames.next())) {
                Ok(Some(Ok(frame))) => Some(Ok(frame)),
                Ok(Some(Err(e))) => Some(Err(e.to_string())),
                Ok(None) => None,
                Err(_) => {
                    log::warn!(
                        "animated image: the {:?} decoder panicked at frame {}",
                        self.format,
                        self.next
                    );
                    Some(Err("the decoder panicked".to_owned()))
                }
            };
            match next {
                Some(Ok(frame)) => {
                    last = Some((self.next, frame.into_buffer()));
                    self.next += 1;
                    *budget = budget.saturating_sub(cost);
                }
                Some(Err(e)) => {
                    log::debug!("animated image: frame {} failed: {e}", self.next);
                    self.failed = true;
                    break;
                }
                None => {
                    // The file has fewer frames than its headers say.
                    self.failed = true;
                    break;
                }
            }
            if *budget == 0 && self.next <= index {
                break;
            }
        }
        if let Some((at, buffer)) = last {
            let mut picture = image::DynamicImage::ImageRgba8(buffer);
            picture.apply_orientation(self.orientation);
            let (width, height) = self.size();
            let size = IntSize::from_wh(width, height)?;
            let mut data = picture.into_rgba8().into_raw();
            premultiply(&mut data);
            let pixmap = Arc::new(Pixmap::from_vec(data, size)?);
            self.current = Some((at, Arc::clone(&pixmap)));
        }
        self.current.clone()
    }

    /// A new decoder over the file, at its first frame.
    fn open(&self) -> Option<image::Frames<'static>> {
        let cursor = Cursor::new(Arc::clone(&self.data));
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(self.memory() as u64 * 2);
        limits.max_image_width = Some(self.width);
        limits.max_image_height = Some(self.height);
        match self.format {
            Format::Gif => {
                let mut decoder = image::codecs::gif::GifDecoder::new(cursor).ok()?;
                decoder.set_limits(limits).ok()?;
                (decoder.dimensions() == (self.width, self.height)).then(|| decoder.into_frames())
            }
            Format::Webp => {
                let mut decoder = image::codecs::webp::WebPDecoder::new(cursor).ok()?;
                // Chromium ignores the background color of the file: the canvas starts
                // transparent and a disposed frame clears to transparent.
                decoder
                    .set_background_color(image::Rgba([0, 0, 0, 0]))
                    .ok()?;
                decoder.set_limits(limits).ok()?;
                (decoder.dimensions() == (self.width, self.height)).then(|| decoder.into_frames())
            }
            Format::Apng => {
                let mut decoder = image::codecs::png::PngDecoder::new(cursor).ok()?;
                decoder.set_limits(limits).ok()?;
                let decoder = decoder.apng().ok()?;
                Some(decoder.into_frames())
            }
        }
    }
}

/// The work of decoding one frame of a canvas.
fn frame_work(width: u32, height: u32) -> u64 {
    (u64::from(width) * u64::from(height)).max(MIN_FRAME_WORK)
}

/// A delay of 10 ms or less is 100 ms (Chromium 148, measured).
fn adjust_delay(ms: u32) -> u32 {
    if ms <= 10 { MIN_DELAY_MS } else { ms }
}

/// What a scan of a container finds.
struct Scan {
    width: u32,
    height: u32,
    delays_ms: Vec<u32>,
    plays: Plays,
}

fn u16_le(data: &[u8], at: usize) -> Option<u32> {
    let bytes: [u8; 2] = data.get(at..at.checked_add(2)?)?.try_into().ok()?;
    Some(u32::from(u16::from_le_bytes(bytes)))
}

fn u32_be(data: &[u8], at: usize) -> Option<u32> {
    let bytes: [u8; 4] = data.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_be_bytes(bytes))
}

fn u24_le(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(3)?)?;
    Some(u32::from(bytes[0]) | u32::from(bytes[1]) << 8 | u32::from(bytes[2]) << 16)
}

/// Skips the data sub-blocks that start at `at`; returns the position after the terminator, or
/// `None` if the data ends first.
fn skip_sub_blocks(data: &[u8], mut at: usize) -> Option<usize> {
    loop {
        let size = usize::from(*data.get(at)?);
        at += 1 + size;
        if size == 0 {
            return (at <= data.len()).then_some(at);
        }
    }
}

/// The frames of a GIF: the delay of each (from the graphic control extension in front of it),
/// the screen size and the loop count. Only frames whose data is complete count.
fn scan_gif(data: &[u8]) -> Option<Scan> {
    if !(data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a")) {
        return None;
    }
    let width = u16_le(data, 6)?;
    let height = u16_le(data, 8)?;
    let flags = *data.get(10)?;
    let mut at = 13;
    if flags & 0x80 != 0 {
        at += 3 << ((flags & 7) + 1);
    }
    let mut delays_ms = Vec::new();
    let mut plays = Plays::Times(1);
    let mut pending_delay = 0u32;
    // A file without the trailer (cut after a frame) plays the frames that it has; so does one
    // whose next block is cut short.
    while let Some(&block) = data.get(at) {
        match block {
            0x21 => {
                let Some(&label) = data.get(at + 1) else {
                    break;
                };
                if label == 0xF9 && data.get(at + 2) == Some(&4) {
                    pending_delay = u16_le(data, at + 4).unwrap_or(0) * 10;
                } else if label == 0xFF
                    && data.get(at + 2) == Some(&11)
                    && data.get(at + 3..at + 14) == Some(b"NETSCAPE2.0")
                    && data.get(at + 14) == Some(&3)
                    && data.get(at + 15) == Some(&1)
                    && let Some(count) = u16_le(data, at + 16)
                {
                    plays = if count == 0 {
                        Plays::Infinite
                    } else {
                        Plays::Times(count + 1)
                    };
                }
                let Some(next) = skip_sub_blocks(data, at + 2) else {
                    break;
                };
                at = next;
            }
            0x2C => {
                let Some(&local) = data.get(at + 9) else {
                    break;
                };
                at += 10;
                if local & 0x80 != 0 {
                    at += 3 << ((local & 7) + 1);
                }
                // The LZW minimum code size, then the data. A frame that is cut short is not
                // played.
                let Some(next) = skip_sub_blocks(data, at + 1) else {
                    break;
                };
                at = next;
                if delays_ms.len() < MAX_FRAMES {
                    delays_ms.push(pending_delay);
                }
                pending_delay = 0;
            }
            _ => break,
        }
    }
    (delays_ms.len() >= 2).then_some(Scan {
        width,
        height,
        delays_ms,
        plays,
    })
}

/// The frames of an animated WebP: the duration of each `ANMF` chunk, the canvas size from
/// `VP8X` and the loop count from `ANIM`.
fn scan_webp(data: &[u8]) -> Option<Scan> {
    let mut at = 12;
    let mut canvas = None;
    let mut plays = Plays::Infinite;
    let mut animated = false;
    let mut delays_ms = Vec::new();
    while let Some(header) = data.get(at..at + 8) {
        let kind = &header[..4];
        let size = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        let body = at + 8;
        let end = body.checked_add(size)?;
        match kind {
            b"VP8X" => {
                animated = data.get(body)? & 0x02 != 0;
                canvas = Some((u24_le(data, body + 4)? + 1, u24_le(data, body + 7)? + 1));
            }
            b"ANIM" => {
                let count = u16_le(data, body + 4)?;
                plays = if count == 0 {
                    Plays::Infinite
                } else {
                    Plays::Times(count)
                };
            }
            b"ANMF" => {
                // The frame header is 16 bytes; a shorter chunk is damaged, and a truncated file
                // shows no animation in Chromium.
                if end > data.len() || size < 16 {
                    return None;
                }
                if delays_ms.len() < MAX_FRAMES {
                    delays_ms.push(u24_le(data, body + 12)?);
                }
            }
            _ => {}
        }
        at = end.checked_add(size & 1)?;
    }
    let (width, height) = canvas?;
    (animated && delays_ms.len() >= 2).then_some(Scan {
        width,
        height,
        delays_ms,
        plays,
    })
}

/// The frames of an APNG: the delay of each `fcTL` chunk, the size from `IHDR` and the number of
/// plays from `acTL`.
fn scan_apng(data: &[u8]) -> Option<Scan> {
    let mut at = 8;
    let mut size = None;
    let mut plays = Plays::Infinite;
    let mut declared = 0;
    let mut delays_ms = Vec::new();
    while at + 8 <= data.len() {
        let length = u32_be(data, at)? as usize;
        let kind = data.get(at + 4..at + 8)?;
        let body = at + 8;
        match kind {
            b"IHDR" => size = Some((u32_be(data, body)?, u32_be(data, body + 4)?)),
            b"acTL" => {
                declared = u32_be(data, body)?;
                let count = u32_be(data, body + 4)?;
                plays = if count == 0 {
                    Plays::Infinite
                } else {
                    Plays::Times(count)
                };
            }
            b"fcTL" => {
                let numerator = u32::from(u16::from_be_bytes([
                    *data.get(body + 20)?,
                    *data.get(body + 21)?,
                ]));
                let denominator = u32::from(u16::from_be_bytes([
                    *data.get(body + 22)?,
                    *data.get(body + 23)?,
                ]));
                let denominator = if denominator == 0 { 100 } else { denominator };
                if delays_ms.len() < MAX_FRAMES {
                    delays_ms.push(
                        (u64::from(numerator) * 1000 / u64::from(denominator))
                            .min(u64::from(u32::MAX)) as u32,
                    );
                }
            }
            b"IEND" => break,
            _ => {}
        }
        at = body.checked_add(length)?.checked_add(4)?;
    }
    let (width, height) = size?;
    // The decoder expects as many frames as `acTL` declares.
    (declared as usize == delays_ms.len() && delays_ms.len() >= 2).then_some(Scan {
        width,
        height,
        delays_ms,
        plays,
    })
}

#[cfg(test)]
mod tests;
