//! `readPixels` into an `ArrayBufferView` (WebGL 1 §5.14.12, WebGL 2
//! §5.14.12 and §5.36 "Reading Pixels Outside the Framebuffer", OpenGL ES
//! 3.0.6 §4.3.2), M23 step 5a4b: the voxel page's probe reads its frames
//! with it. The browser checks the call on the shadow state, asks the GPU
//! process for the part of the rectangle that lies inside the read buffer
//! (tight rows, in parts of at most 64 MiB) and places the rows in the
//! destination with the page's pack parameters itself; bytes of pixels
//! outside the read buffer stay as they were.
//!
//! The form with a `PIXEL_PACK_BUFFER` offset gives `INVALID_OPERATION`:
//! no buffer can be bound there in M23 (ADR 0060 section 10).

use swb_gpu_ipc::{ErrorCode, PixelFormat, PixelStore, PixelType, ReadRequest, SizedFormat};

use super::context::Context;
use super::extensions::read_pairs;
use super::formats::{
    FLOAT, HALF_FLOAT, UNSIGNED_INT_2_10_10_10_REV, UNSIGNED_INT_10F_11F_11F_REV, UNSIGNED_SHORT,
};
use super::textures::{group_size, transfer_size};
use super::uniforms::ValueClass;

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
        INT => &["Int32"],
        UNSIGNED_INT | UNSIGNED_INT_2_10_10_10_REV | UNSIGNED_INT_10F_11F_11F_REV => &["Uint32"],
        UNSIGNED_SHORT | HALF_FLOAT => &["Uint16"],
        FLOAT => &["Float32"],
        _ => &[],
    };
    element.is_some_and(|e| names.contains(&e))
}

/// The `format` and `type` that a read buffer of `class` takes (OpenGL ES
/// 3.0.6 §4.3.2: normalized fixed point `RGBA`/`UNSIGNED_BYTE`, signed
/// integer `RGBA_INTEGER`/`INT`, unsigned integer
/// `RGBA_INTEGER`/`UNSIGNED_INT`; swb's implementation pair,
/// `IMPLEMENTATION_COLOR_READ_FORMAT` and `_TYPE`, is `RGBA`/`UNSIGNED_BYTE`
/// too).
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
    /// The [`ReadSource`] of the read buffer (`extensions::read_pairs` for
    /// the floating-point and normalized formats); the errors of
    /// [`Context::read_image`].
    fn read_source_pairs(&self) -> Result<ReadSource, ErrorCode> {
        let (size, info, attached) = self.read_image()?;
        let sized = attached
            .and_then(|a| self.attached_image(a))
            .and_then(|facts| SizedFormat::from_gl(facts.format));
        let pairs = read_pairs(&info, sized).unwrap_or_else(|| vec![pair_of(info.class)]);
        Ok((size, pairs))
    }

    /// `readPixels(x, y, width, height, format, type, dstData[, dstOffset])`:
    /// the checks, then the read. `None` when nothing is written (an error,
    /// a lost context, an empty rectangle).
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
        let [x, y, width, height] = rect;
        let (element, available) = match destination {
            ReadDestination::Null | ReadDestination::OutOfRange => {
                self.error(ErrorCode::InvalidValue);
                return None;
            }
            ReadDestination::View { element, len } => (element, len),
        };
        // The enums before the size (Chromium, measured: probe case
        // `read-pixels`).
        let (Some(pixel_format), Some(pixel_type)) =
            (PixelFormat::from_gl(format), PixelType::from_gl(kind))
        else {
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
        if !pairs.contains(&(format, kind)) || !view_matches(kind, element) {
            self.error(ErrorCode::InvalidOperation);
            return None;
        }
        let group = group_size(format, kind)?;
        let pack = self.shadow.textures.store.pack();
        let needed =
            transfer_size(group, [width, height, 1], &pack).and_then(|n| usize::try_from(n).ok());
        let Some(needed) = needed.filter(|&n| n <= available) else {
            self.error(ErrorCode::InvalidOperation);
            return None;
        };
        if width == 0 || height == 0 {
            return None;
        }
        let place = Placement::new(group, width, &pack);
        let inside = clip([x, y], [width, height], size)?;
        if !self.page.apply_resize(&self.shared) {
            self.live();
            return None;
        }
        let pixels = self.read_rows(inside, (pixel_format, pixel_type), group)?;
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

    /// `readPixels` with a `PIXEL_PACK_BUFFER` offset: no buffer is bound
    /// there (WebGL 2 §5.14.12: `INVALID_OPERATION`).
    pub(crate) fn read_pixels_to_buffer(&mut self) {
        if self.live() {
            self.error(ErrorCode::InvalidOperation);
        }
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
