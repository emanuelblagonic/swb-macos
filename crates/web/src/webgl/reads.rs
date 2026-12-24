//! `readPixels` into an `ArrayBufferView` (WebGL 1 §5.14.12, WebGL 2
//! §5.14.12 and §5.36 "Reading Pixels Outside the Framebuffer", OpenGL ES
//! 3.0.6 §4.3.2), M23 step 5a4b: the voxel page's probe reads its frames
//! with it. The browser checks the call on the shadow state, asks the GPU
//! process for the part of the rectangle that lies inside the read buffer
//! (tight rows, in parts of at most 64 MiB) and places the rows in the
//! destination with the page's pack parameters itself; bytes of pixels
//! outside the read buffer stay as they were.
//!
//! The form with an offset writes into the buffer bound to
//! `PIXEL_PACK_BUFFER` (ADR 0181 section 3): the GPU process reads the
//! part inside the read buffer straight into the buffer, with pack
//! parameters that the browser computes so that each pixel has its place
//! of the whole transfer.

use swb_gpu_ipc::{
    Command, ErrorCode, ExtCommand, PixelFormat, PixelStore, PixelType, ReadRequest, SizedFormat,
};

use super::context::Context;
use super::extensions::read_pairs;
use super::formats::{
    BYTE, DEPTH_COMPONENT, DEPTH_STENCIL, FLOAT, FLOAT_32_UNSIGNED_INT_24_8_REV, HALF_FLOAT,
    LUMINANCE, LUMINANCE_ALPHA, SHORT, UNSIGNED_INT_2_10_10_10_REV, UNSIGNED_INT_10F_11F_11F_REV,
    UNSIGNED_INT_24_8, UNSIGNED_SHORT, UNSIGNED_SHORT_4_4_4_4, UNSIGNED_SHORT_5_5_5_1,
    UNSIGNED_SHORT_5_6_5,
};
use super::pixel_buffers::{ends_inside, type_bytes};
use super::textures::{group_size, transfer_size};
use super::uniforms::ValueClass;
use super::uploads::store_takes;

const RGBA: u32 = 0x1908;
const RGBA_INTEGER: u32 = 0x8D99;
const UNSIGNED_BYTE: u32 = 0x1401;
const INT: u32 = 0x1404;
const UNSIGNED_INT: u32 = 0x1405;

/// The destination of a `readPixels` call, as the bindings found it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ReadDestination {
    /// `dstData` is `null`.
    Null,
    /// `dstOffset` is past the end of the view.
    OutOfRange,
    /// The view: the name of its element type (`None` for a `DataView`) and
    /// its bytes from `dstOffset` on.
    View {
        element: Option<&'static str>,
        len: usize,
    },
}

/// The pixels that a `readPixels` call read, and where they go.
#[derive(Debug)]
pub(crate) struct PixelRows {
    /// The bytes of the destination that the call covers (from
    /// `dstOffset`).
    pub(crate) len: usize,
    /// Each row inside the read buffer: its offset in the destination and
    /// its range in `pixels`.
    rows: Vec<(usize, std::ops::Range<usize>)>,
    pixels: Vec<u8>,
}

impl PixelRows {
    /// The rows that the call writes: each one's offset in the destination
    /// (from `dstOffset`) and its bytes. The bytes between rows (the
    /// padding of the pack parameters) are not written, so the caller
    /// copies only these ranges.
    pub(crate) fn segments(&self) -> impl Iterator<Item = (usize, &[u8])> {
        self.rows.iter().filter_map(|(offset, range)| {
            let bytes = self.pixels.get(range.clone())?;
            (offset.checked_add(bytes.len())? <= self.len).then_some((*offset, bytes))
        })
    }
}

/// The typed array that `readPixels` of `type` writes (WebGL 2 §5.14.12:
/// the type of the view must match `type`).
fn view_matches(kind: u32, element: Option<&str>) -> bool {
    let names: &[&str] = match kind {
        UNSIGNED_BYTE => &["Uint8", "Uint8Clamped"],
        BYTE => &["Int8"],
        INT => &["Int32"],
        UNSIGNED_INT | UNSIGNED_INT_2_10_10_10_REV | UNSIGNED_INT_10F_11F_11F_REV => &["Uint32"],
        UNSIGNED_SHORT
        | HALF_FLOAT
        | UNSIGNED_SHORT_5_6_5
        | UNSIGNED_SHORT_4_4_4_4
        | UNSIGNED_SHORT_5_5_5_1 => &["Uint16"],
        SHORT => &["Int16"],
        FLOAT => &["Float32"],
        _ => &[],
    };
    element.is_some_and(|e| names.contains(&e))
}

/// The `format` and `type` that a read buffer of `class` takes when
/// `extensions::read_pairs` has no pairs for its format (OpenGL ES 3.0.6
/// §4.3.2: normalized fixed point `RGBA`/`UNSIGNED_BYTE`, signed integer
/// `RGBA_INTEGER`/`INT`, unsigned integer `RGBA_INTEGER`/`UNSIGNED_INT`).
fn pair_of(class: ValueClass) -> (u32, u32) {
    match class {
        ValueClass::Float => (RGBA, UNSIGNED_BYTE),
        ValueClass::Int => (RGBA_INTEGER, INT),
        ValueClass::Uint => (RGBA_INTEGER, UNSIGNED_INT),
    }
}

/// The size of a read buffer and the `format` and `type` pairs that a read
/// from it takes.
type ReadSource = ([u32; 2], Vec<(u32, u32)>);

impl Context {
    /// The [`ReadSource`] of the read buffer (`extensions::read_pairs`);
    /// the errors of [`Context::read_image`].
    fn read_source_pairs(&self) -> Result<ReadSource, ErrorCode> {
        let (size, info, attached) = self.read_image()?;
        let sized = attached
            .and_then(|a| self.attached_image(a))
            .and_then(|facts| SizedFormat::from_gl(facts.format));
        let pairs = read_pairs(&info, sized).unwrap_or_else(|| vec![pair_of(info.class)]);
        Ok((size, pairs))
    }

    /// The checks of `readPixels` that both destinations share, in
    /// Chromium's order (probe cases `read-pixels` and `pbo`): the enums
    /// (`INVALID_ENUM`), the size (`INVALID_VALUE`), the read buffer, the
    /// pair of `format` and `type` and the type of the view, and a
    /// transfer size that no destination has (`INVALID_OPERATION`).
    fn checked_read(&mut self, rect: [i32; 4], format: u32, kind: u32, into: Into) -> Option<Read> {
        let [x, y, width, height] = rect;
        // No read buffer has these: they are formats and types of uploads
        // only (Chromium, measured: probe case `read-formats`).
        let upload_only = matches!(
            format,
            LUMINANCE | LUMINANCE_ALPHA | DEPTH_COMPONENT | DEPTH_STENCIL
        ) || matches!(kind, UNSIGNED_INT_24_8 | FLOAT_32_UNSIGNED_INT_24_8_REV);
        let (Some(pixel_format), Some(pixel_type), false) = (
            PixelFormat::from_gl(format),
            PixelType::from_gl(kind),
            upload_only,
        ) else {
            self.error(ErrorCode::InvalidEnum);
            return None;
        };
        let (Ok(width), Ok(height)) = (u32::try_from(width), u32::try_from(height)) else {
            self.error(ErrorCode::InvalidValue);
            return None;
        };
        let (size, pairs) = match self.read_source_pairs() {
            Ok(source) => source,
            Err(code) => {
                self.error(code);
                return None;
            }
        };
        let view_fits = match into {
            Into::View(element) => view_matches(kind, element),
            Into::PackBuffer => true,
        };
        if !pairs.contains(&(format, kind)) || !view_fits {
            self.error(ErrorCode::InvalidOperation);
            return None;
        }
        let group = group_size(format, kind)?;
        let pack = self.shadow.textures.store.pack();
        // The constraints of the pack parameters (`uploads::store_takes`),
        // then a transfer size that no destination has.
        let needed = Some(&pack)
            .filter(|pack| store_takes(pack, [width, height, 1], false))
            .and_then(|pack| transfer_size(group, [width, height, 1], pack));
        let Some(needed) = needed else {
            self.error(ErrorCode::InvalidOperation);
            return None;
        };
        Some(Read {
            corner: [x, y],
            size: [width, height],
            pair: (pixel_format, pixel_type),
            group,
            pack,
            needed,
            buffer: size,
        })
    }

    /// `readPixels(x, y, width, height, format, type, dstData[, dstOffset])`:
    /// the checks, then the read. `None` when nothing is written (an error,
    /// a lost context, an empty rectangle). With a buffer bound to
    /// `PIXEL_PACK_BUFFER` the call is `INVALID_OPERATION`, before every
    /// other check (ADR 0181 section 3).
    pub(crate) fn read_pixels(
        &mut self,
        rect: [i32; 4],
        format: u32,
        kind: u32,
        destination: ReadDestination,
    ) -> Option<PixelRows> {
        if !self.live() {
            return None;
        }
        if self.shadow.pixel.pack.is_some() {
            self.error(ErrorCode::InvalidOperation);
            return None;
        }
        let (element, available) = match destination {
            ReadDestination::Null | ReadDestination::OutOfRange => {
                self.error(ErrorCode::InvalidValue);
                return None;
            }
            ReadDestination::View { element, len } => (element, len),
        };
        let read = self.checked_read(rect, format, kind, Into::View(element))?;
        let Some(needed) = usize::try_from(read.needed)
            .ok()
            .filter(|&n| n <= available)
        else {
            self.error(ErrorCode::InvalidOperation);
            return None;
        };
        let ([x, y], [width, height], group) = (read.corner, read.size, read.group);
        if width == 0 || height == 0 {
            return None;
        }
        let place = Placement::new(group, width, &read.pack);
        let inside = clip([x, y], [width, height], read.buffer)?;
        if !self.page.apply_resize(&self.shared) {
            self.live();
            return None;
        }
        let pixels = self.read_rows(inside, read.pair, group)?;
        let row_bytes = inside.width as usize * group as usize;
        let rows = (0..inside.height)
            .map(|r| {
                // The corner of the part inside, from the rectangle's (both
                // at least 0; i64: no overflow for any i32 corner).
                let row = (i64::from(inside.y) - i64::from(y)) as u64 + u64::from(r);
                let column = (i64::from(inside.x) - i64::from(x)) as u64;
                let start = r as usize * row_bytes;
                (place.offset(row, column), start..start + row_bytes)
            })
            .collect();
        Some(PixelRows {
            len: needed,
            rows,
            pixels,
        })
    }

    /// `readPixels(x, y, width, height, format, type, offset)`: the pixels
    /// go into the buffer bound to `PIXEL_PACK_BUFFER`, from its byte
    /// `offset` on (ADR 0181 section 3). The checks in Chromium's order:
    /// a negative offset (`INVALID_VALUE`), the buffer
    /// (`INVALID_OPERATION`), the checks of the other form, then an offset
    /// that is not a multiple of the type's size and a transfer that does
    /// not end inside the buffer (`INVALID_OPERATION`).
    ///
    /// The GPU process gets the part of the rectangle inside the read
    /// buffer, with pack parameters that put its pixels where the whole
    /// rectangle has them, so the bytes of the pixels outside stay as they
    /// were (WebGL 1 "Reading Pixels Outside the Framebuffer").
    pub(crate) fn read_pixels_to_buffer(
        &mut self,
        rect: [i32; 4],
        format: u32,
        kind: u32,
        offset: i64,
    ) {
        if !self.live() {
            return;
        }
        let Ok(offset) = u64::try_from(offset) else {
            self.error(ErrorCode::InvalidValue);
            return;
        };
        let Some(buffer) = self.shadow.pixel.pack else {
            self.error(ErrorCode::InvalidOperation);
            return;
        };
        let Some(read) = self.checked_read(rect, format, kind, Into::PackBuffer) else {
            return;
        };
        // The last: a buffer that transform feedback holds
        // (`transform_feedback.rs`).
        if !offset.is_multiple_of(type_bytes(kind))
            || !ends_inside(offset, read.needed, self.buffer_size(buffer))
            || self.feedback_refuses(buffer)
        {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        let Some((inside, pack)) = read.inside() else {
            return;
        };
        self.record(&Command::Ext(ExtCommand::PackPixels {
            x: inside.x,
            y: inside.y,
            width: inside.width,
            height: inside.height,
            format: read.pair.0,
            kind: read.pair.1,
            pack,
            offset,
        }));
    }

    /// Reads the rectangle `inside` (within the read buffer) in parts of at
    /// most 64 MiB: tight rows, the bottom row first. `None` if a read
    /// failed.
    fn read_rows(
        &mut self,
        inside: Rect,
        (format, kind): (PixelFormat, PixelType),
        group: u64,
    ) -> Option<Vec<u8>> {
        let row_bytes = u64::from(inside.width) * group;
        let rows_per_part = (swb_gpu_ipc::AREA_MAX / row_bytes.max(1)).max(1);
        let mut pixels = Vec::new();
        let mut done = 0u64;
        while done < u64::from(inside.height) {
            let rows = rows_per_part.min(u64::from(inside.height) - done);
            let request = ReadRequest::Pixels {
                x: inside.x,
                y: inside
                    .y
                    .saturating_add(i32::try_from(done).unwrap_or(i32::MAX)),
                width: inside.width,
                height: rows as u32,
                format,
                kind,
                pack: PixelStore::TIGHT,
                offset: 0,
            };
            let len = rows * row_bytes;
            if len > swb_gpu_ipc::AREA_MAX {
                // A row of more than 64 MiB: wider than any read buffer.
                self.error(ErrorCode::OutOfMemory);
                return None;
            }
            let read = match self.page.sink.try_borrow_mut() {
                Ok(mut sink) => sink.read_pixels(self.shared.id, request, len),
                Err(_) => Err(swb_gpu_ipc::HostError::ProcessEnded),
            };
            match read {
                Ok(part) => pixels.extend_from_slice(&part),
                Err(error) => {
                    // A lost context or an ended GPU process shows at the
                    // end of the task (`PageGl::check_lost`), as for the
                    // reads of the canvas; the destination stays as it was.
                    log::warn!("WebGL: readPixels gave no pixels ({error})");
                    return None;
                }
            }
            done += rows;
        }
        Some(pixels)
    }
}

/// Where a `readPixels` call writes.
#[derive(Clone, Copy)]
enum Into {
    /// A view, with the name of the type of its elements (`None`: a
    /// `DataView`).
    View(Option<&'static str>),
    /// The buffer bound to `PIXEL_PACK_BUFFER`.
    PackBuffer,
}

/// A `readPixels` call after the checks that do not concern its
/// destination.
struct Read {
    corner: [i32; 2],
    size: [u32; 2],
    pair: (PixelFormat, PixelType),
    group: u64,
    pack: PixelStore,
    /// The bytes of the transfer with `pack`.
    needed: u64,
    /// The size of the read buffer.
    buffer: [u32; 2],
}

impl Read {
    /// The part of the rectangle inside the read buffer, and the pack
    /// parameters with which a read of that part alone writes each pixel
    /// at its place in the whole transfer: the row length of the whole
    /// rectangle, and the rows and pixels before the part as skips. `None`
    /// if no pixel is inside.
    fn inside(&self) -> Option<(Rect, PixelStore)> {
        let inside = clip(self.corner, self.size, self.buffer)?;
        let before = |part: i32, whole: i32| u32::try_from(i64::from(part) - i64::from(whole)).ok();
        let row_length = if self.pack.row_length > 0 {
            self.pack.row_length
        } else {
            self.size[0]
        };
        let pack = PixelStore {
            row_length,
            skip_pixels: self
                .pack
                .skip_pixels
                .checked_add(before(inside.x, self.corner[0])?)?,
            skip_rows: self
                .pack
                .skip_rows
                .checked_add(before(inside.y, self.corner[1])?)?,
            ..self.pack
        };
        // The protocol takes values up to `i32::MAX`; a larger skip has no
        // buffer (the transfer is at most the buffer's size).
        let max = i32::MAX as u32;
        (pack.skip_pixels <= max && pack.skip_rows <= max).then_some((inside, pack))
    }
}

/// A rectangle of pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

/// The part of the rectangle at `[x, y]` of `[width, height]` inside a read
/// buffer of `size`; `None` if no pixel is inside.
fn clip([x, y]: [i32; 2], [width, height]: [u32; 2], size: [u32; 2]) -> Option<Rect> {
    let x0 = i64::from(x).max(0);
    let y0 = i64::from(y).max(0);
    let x1 = (i64::from(x) + i64::from(width)).min(i64::from(size[0]));
    let y1 = (i64::from(y) + i64::from(height)).min(i64::from(size[1]));
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some(Rect {
        x: i32::try_from(x0).ok()?,
        y: i32::try_from(y0).ok()?,
        width: u32::try_from(x1 - x0).ok()?,
        height: u32::try_from(y1 - y0).ok()?,
    })
}

/// Where the pack parameters put a pixel in the destination (OpenGL ES
/// 3.0.6 §4.3.2 with §3.7.4).
struct Placement {
    group: u64,
    stride: u64,
    start: u64,
}

impl Placement {
    fn new(group: u64, width: u32, pack: &PixelStore) -> Placement {
        let row = if pack.row_length > 0 {
            u64::from(pack.row_length)
        } else {
            u64::from(width)
        };
        let stride = (row * group).next_multiple_of(u64::from(pack.alignment.max(1)));
        let start = u64::from(pack.skip_rows) * stride + u64::from(pack.skip_pixels) * group;
        Placement {
            group,
            stride,
            start,
        }
    }

    /// The offset of the pixel `column` of row `row` (both from the
    /// rectangle's corner). Within the checked transfer size.
    fn offset(&self, row: u64, column: u64) -> usize {
        (self.start + row * self.stride + column * self.group) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::{PixelRows, Placement, Rect, clip};
    use swb_gpu_ipc::PixelStore;

    #[test]
    fn clips_to_the_read_buffer() {
        assert_eq!(
            clip([-2, -1], [5, 4], [3, 2]),
            Some(Rect {
                x: 0,
                y: 0,
                width: 3,
                height: 2
            })
        );
        assert_eq!(clip([3, 0], [2, 2], [3, 2]), None);
        assert_eq!(clip([0, 0], [0, 2], [3, 2]), None);
        assert_eq!(clip([i32::MAX, 0], [u32::MAX, 1], [3, 2]), None);
        assert_eq!(
            clip([i32::MIN, 1], [u32::MAX, 1], [3, 2]),
            Some(Rect {
                x: 0,
                y: 1,
                width: 3,
                height: 1
            })
        );
    }

    #[test]
    fn places_rows_with_the_pack_parameters() {
        let pack = PixelStore {
            alignment: 8,
            row_length: 3,
            skip_pixels: 1,
            skip_rows: 2,
            ..PixelStore::TIGHT
        };
        let place = Placement::new(4, 2, &pack);
        // A row of 3 groups of 4 bytes, aligned to 8: 16 bytes.
        assert_eq!(place.offset(0, 0), 2 * 16 + 4);
        assert_eq!(place.offset(1, 1), 2 * 16 + 4 + 16 + 4);
    }

    #[test]
    fn the_segments_are_the_rows_only() {
        // A 1 x 1 read at the end of a large destination: one segment of 4
        // bytes, not the span from the start.
        let far = 1 << 30;
        let rows = PixelRows {
            len: far + 4,
            rows: vec![(far, 0..4)],
            pixels: vec![1, 2, 3, 4],
        };
        let all: Vec<_> = rows.segments().collect();
        assert_eq!(all, vec![(far, &[1u8, 2, 3, 4][..])]);
        // A row that reaches past `len` is dropped.
        let bad = PixelRows {
            len: 2,
            rows: vec![(0, 0..4)],
            pixels: vec![1, 2, 3, 4],
        };
        assert_eq!(bad.segments().count(), 0);
    }
}
