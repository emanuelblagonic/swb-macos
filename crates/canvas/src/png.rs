//! `toDataURL()`: the PNG of the bitmap (HTML "serialize a bitmap as a
//! file", <https://html.spec.whatwg.org/multipage/canvas.html#a-serialisation-of-the-bitmap-as-a-file>;
//! PNG: <https://www.w3.org/TR/png-3/>).
//!
//! The pixels are the straight RGBA that `getImageData` reads (Chromium's
//! unpremultiplication), 8 bits per channel, no filtering, the rows
//! compressed with zlib (`flate2`). Chromium's bytes are those of its own
//! encoder and are not matched: a script that reads the pixels back gets the
//! same pixels.

use std::io::Write;

use flate2::Compression;
use flate2::write::ZlibEncoder;

use crate::color;
use crate::{ByteCharge, Canvas, DocumentCanvasState, MAX_PIXELS, MAX_SIDE, Pixmap, get};

/// The work of encoding one pixel, in solid pixels (about 6 ns with the
/// fast compression level).
const PIXEL_WORK: u64 = 3;

/// The PNG signature.
const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// The largest PNG that [`Canvas::to_png`] makes: 64 MiB.
const MAX_PNG_BYTES: usize = 64 << 20;

impl Canvas {
    /// The bitmap as a PNG file, or `None` if the canvas has no bitmap
    /// (size 0, or past a limit), the task's work does not allow the
    /// encoding, or the file would pass [`MAX_PNG_BYTES`] (the script gets
    /// `data:,` then).
    pub fn to_png(&self) -> Option<Vec<u8>> {
        encode_pixmap(self.bitmap.as_ref()?, &self.budget)
    }

    /// Takes the work and the memory of encoding the bitmap as a JPEG or a
    /// WebP (the caller encodes, `bytes_per_pixel` is the memory of the
    /// encoder's copy); `None` (with the one warning) when the task's work or
    /// the document's memory does not allow it. The memory comes back when
    /// the charge is dropped.
    pub fn encode_allowed(&self, bytes_per_pixel: u64) -> Option<ByteCharge> {
        charge_lossy(&self.budget, self.width, self.height, bytes_per_pixel)
    }

    /// [`Canvas::encode_allowed`] for `pixels` that are not the canvas's
    /// bitmap (the drawing buffer of a WebGL context), which can have
    /// another size.
    pub fn encode_allowed_of(&self, pixels: &Pixmap, bytes_per_pixel: u64) -> Option<ByteCharge> {
        charge_lossy(
            &self.budget,
            pixels.width(),
            pixels.height(),
            bytes_per_pixel,
        )
    }

    /// The PNG of a transparent image of `width` by `height` pixels: what
    /// `toDataURL()` gives for a canvas that has no context. It builds no
    /// bitmap, and its work is charged to `budget` like [`Canvas::to_png`].
    /// `None` for a size that a canvas has no bitmap for, or past the work
    /// budget.
    pub fn blank_png(width: u32, height: u32, budget: &DocumentCanvasState) -> Option<Vec<u8>> {
        let pixels = u64::from(width) * u64::from(height);
        if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE || pixels > MAX_PIXELS
        {
            return None;
        }
        charge(budget, width, height)?;
        encode(width, height, |_, _| Some(()))
    }
}

/// The PNG file of the premultiplied `pixels`, charged to `budget` (see
/// [`Canvas::to_png`]).
pub(crate) fn encode_pixmap(pixels: &Pixmap, budget: &DocumentCanvasState) -> Option<Vec<u8>> {
    let (width, height) = (pixels.width(), pixels.height());
    charge(budget, width, height)?;
    let data = pixels.data();
    encode(width, height, |y, row| {
        for x in 0..width {
            let p = get(data, width, x, y)?;
            row.extend_from_slice(&color::straight(p));
        }
        Some(())
    })
}

/// The PNG file of `width` by `height` straight RGBA `pixels`, charged to
/// `budget` (see [`Canvas::to_png`]). `None` also for a size of 0 and for
/// pixels of another length.
pub(crate) fn encode_straight(
    width: u32,
    height: u32,
    pixels: &[u8],
    budget: &DocumentCanvasState,
) -> Option<Vec<u8>> {
    let row_bytes = usize::try_from(width).ok()?.checked_mul(4)?;
    let len = row_bytes.checked_mul(usize::try_from(height).ok()?)?;
    if len == 0 || pixels.len() != len {
        return None;
    }
    charge(budget, width, height)?;
    let mut rows = pixels.chunks_exact(row_bytes);
    encode(width, height, |_, row| {
        row.extend_from_slice(rows.next()?);
        Some(())
    })
}

/// Takes the work of encoding `width` by `height` pixels from the task's
/// budget; `None` (with the one warning) if it does not fit.
fn charge(budget: &DocumentCanvasState, width: u32, height: u32) -> Option<()> {
    let cost = (u64::from(width) * u64::from(height)).saturating_mul(PIXEL_WORK);
    if cost > budget.work_left() {
        budget.note_skipped("a toDataURL");
        return None;
    }
    budget.spend_work(cost).then_some(())
}

/// The work of encoding one pixel as a JPEG or a lossless WebP, in solid
/// pixels. Measured in a release build on 16.7 Mpx: a JPEG takes 15 ns a
/// pixel (a gradient) to 35 ns (noise), a lossless WebP 3 ns to 7 ns, a PNG
/// about 6 ns for [`PIXEL_WORK`] of 3. A task exports about 33 Mpx (a canvas
/// of 5,800 x 5,800), in one second at most.
const LOSSY_PIXEL_WORK: u64 = 8;

/// [`charge`] for the JPEG and WebP encoders, which also hold a copy of the
/// pixels while they run.
fn charge_lossy(
    budget: &DocumentCanvasState,
    width: u32,
    height: u32,
    bytes_per_pixel: u64,
) -> Option<ByteCharge> {
    let pixels = u64::from(width) * u64::from(height);
    let cost = pixels.saturating_mul(LOSSY_PIXEL_WORK);
    if cost > budget.work_left() {
        budget.note_skipped("an export of a bitmap");
        return None;
    }
    let held = budget.charge(pixels.saturating_mul(bytes_per_pixel));
    if held.is_none() {
        budget.note_skipped("an export of a bitmap (memory)");
        return None;
    }
    budget.spend_work(cost).then_some(())?;
    held
}

/// The PNG file of `height` rows of `width` pixels. `fill(y, row)` appends
/// the 4 bytes of each pixel of row `y` to `row`, which starts with the
/// filter byte 0; an empty `row` is all-zero (transparent). The rows go
/// through zlib one at a time.
fn encode(
    width: u32,
    height: u32,
    mut fill: impl FnMut(u32, &mut Vec<u8>) -> Option<()>,
) -> Option<Vec<u8>> {
    let row_bytes = width as usize * 4;
    let mut zlib = ZlibEncoder::new(Vec::new(), Compression::fast());
    let mut row = Vec::with_capacity(row_bytes + 1);
    for y in 0..height {
        row.clear();
        row.push(0u8);
        fill(y, &mut row)?;
        row.resize(row_bytes + 1, 0);
        zlib.write_all(&row).ok()?;
    }
    let compressed = zlib.finish().ok()?;
    if compressed.len() > MAX_PNG_BYTES {
        return None;
    }
    let mut out = Vec::with_capacity(compressed.len() + 64);
    out.extend_from_slice(&SIGNATURE);
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    // 8 bits, color type 6 (RGBA), deflate, no filter method, no interlace.
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut out, *b"IHDR", &header);
    chunk(&mut out, *b"IDAT", &compressed);
    chunk(&mut out, *b"IEND", &[]);
    Some(out)
}

/// Appends a chunk: length, type, data, CRC of type and data.
fn chunk(out: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) {
    let length = u32::try_from(data.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(&kind);
    out.extend_from_slice(data);
    let mut crc = Crc::new();
    crc.update(&kind);
    crc.update(data);
    out.extend_from_slice(&crc.finish().to_be_bytes());
}

/// CRC-32 of PNG (ISO 3309, polynomial 0xEDB88320, reflected).
struct Crc {
    table: [u32; 256],
    value: u32,
}

impl Crc {
    fn new() -> Crc {
        let mut table = [0u32; 256];
        for (n, entry) in table.iter_mut().enumerate() {
            let mut c = n as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
            *entry = c;
        }
        Crc {
            table,
            value: 0xFFFF_FFFF,
        }
    }

    fn update(&mut self, bytes: &[u8]) {
        for &b in bytes {
            let index = ((self.value ^ u32::from(b)) & 0xFF) as usize;
            self.value = self.table[index] ^ (self.value >> 8);
        }
    }

    fn finish(&self) -> u32 {
        self.value ^ 0xFFFF_FFFF
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::red;

    #[test]
    fn crc_of_the_standard_check_string() {
        let mut crc = Crc::new();
        crc.update(b"123456789");
        assert_eq!(crc.finish(), 0xCBF4_3926);
    }

    /// Straight pixels go into the file as they are, also colors under an
    /// alpha of 0; pixels of another length give no file.
    #[test]
    fn straight_pixels_keep_their_colors() {
        let memory = DocumentCanvasState::default();
        let pixels = [255, 191, 128, 1, 9, 8, 7, 0];
        let png = encode_straight(1, 2, &pixels, &memory).expect("png");
        // The signature, the header chunk of 25 bytes, then the data chunk.
        let data = png.get(33..).expect("a data chunk");
        let length = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
        assert_eq!(&data[4..8], b"IDAT");
        let mut rows = Vec::new();
        let mut zlib = flate2::read::ZlibDecoder::new(&data[8..8 + length]);
        std::io::Read::read_to_end(&mut zlib, &mut rows).expect("zlib");
        assert_eq!(rows, [0, 255, 191, 128, 1, 0, 9, 8, 7, 0]);
        assert!(encode_straight(1, 3, &pixels, &memory).is_none());
        assert!(encode_straight(0, 2, &[], &memory).is_none());
    }

    #[test]
    fn the_png_decodes_to_the_pixels() {
        let memory = DocumentCanvasState::default();
        let mut c = Canvas::new(5, 3, false, &memory);
        c.state_mut().fill = red();
        c.fill_rect(1.0, 1.0, 2.0, 1.0);
        c.state_mut().fill.color = [10, 20, 30, 128];
        c.fill_rect(4.0, 2.0, 1.0, 1.0);
        let png = c.to_png().expect("png");
        assert_eq!(&png[..8], &SIGNATURE);
        let decoded = Pixmap::decode_png(&png).expect("decodes");
        assert_eq!((decoded.width(), decoded.height()), (5, 3));
        let px = |x: u32, y: u32| {
            let p = decoded.pixel(x, y).expect("pixel");
            [p.red(), p.green(), p.blue(), p.alpha()]
        };
        assert_eq!(px(0, 0), [0, 0, 0, 0]);
        assert_eq!(px(1, 1), [255, 0, 0, 255]);
        assert_eq!(px(2, 1), [255, 0, 0, 255]);
        // The straight color 10, 20, 30 at alpha 128 comes back premultiplied
        // by the decoder; the alpha is exact.
        assert_eq!(px(4, 2)[3], 128);
    }

    #[test]
    fn a_canvas_without_a_bitmap_has_no_png() {
        let memory = DocumentCanvasState::default();
        assert!(Canvas::new(0, 4, false, &memory).to_png().is_none());
        assert!(Canvas::new(40_000, 1, false, &memory).to_png().is_none());
    }

    #[test]
    fn a_blank_png_decodes_to_transparent_pixels_and_is_charged() {
        let memory = DocumentCanvasState::default();
        let before = memory.work_left();
        let png = Canvas::blank_png(7, 5, &memory).expect("png");
        assert!(memory.work_left() < before);
        let decoded = Pixmap::decode_png(&png).expect("decodes");
        assert_eq!((decoded.width(), decoded.height()), (7, 5));
        assert!(decoded.data().iter().all(|&b| b == 0));
        // The same bytes as a canvas with a bitmap that was never drawn on.
        let canvas = Canvas::new(7, 5, false, &memory);
        assert_eq!(canvas.to_png().as_deref(), Some(&png[..]));
    }

    #[test]
    fn blank_pngs_stop_at_the_work_budget_and_the_size_limits() {
        let memory = DocumentCanvasState::default();
        assert!(Canvas::blank_png(0, 4, &memory).is_none());
        assert!(Canvas::blank_png(40_000, 1, &memory).is_none());
        // 8192 x 8192 x 3 work units: one fits in a task, a second does not.
        assert!(Canvas::blank_png(8192, 8192, &memory).is_some());
        assert!(Canvas::blank_png(8192, 8192, &memory).is_none());
        memory.begin_task();
        assert!(Canvas::blank_png(8192, 8192, &memory).is_some());
    }

    #[test]
    fn the_encoding_is_charged_to_the_task() {
        let memory = DocumentCanvasState::default();
        let c = Canvas::new(64, 64, false, &memory);
        let before = memory.work_left();
        assert!(c.to_png().is_some());
        assert!(memory.work_left() < before);
    }
}
