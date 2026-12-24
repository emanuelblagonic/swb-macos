//! The storage of the drawing buffer that a page chooses (WebGL 1 "The
//! Drawing Buffer", ADR 0060 section 10): `drawingBufferStorage`,
//! `drawingBufferFormat`, and the clear at a new `drawingBufferColorSpace`.
//!
//! The rules and their order are Chromium's (probe case `storage`): a
//! side of 0 or over the limit is `INVALID_VALUE`, then a context without
//! alpha is `INVALID_OPERATION`, then a format outside `RGBA8`,
//! `SRGB8_ALPHA8` and (with a float color buffer extension) `RGBA16F` is
//! `INVALID_ENUM`. The new buffer is cleared, also when nothing changes.
//! The size of the canvas does not change; when it changes later, the
//! drawing buffer takes its size again and keeps the format.
//!
//! A size that the memory of the page or the area bound of a drawing
//! buffer does not hold becomes smaller, as at a resize of the canvas
//! (ADR 0181 sections 5 and 6): the page reads the real size from
//! `drawingBufferWidth` and `drawingBufferHeight`.
//!
//! <https://registry.khronos.org/webgl/specs/latest/1.0/#THE_DRAWING_BUFFER>

use swb_gpu_ipc::{Command, ErrorCode, ExtCommand, Extension, RenderbufferFormat, SizedFormat};

use super::context::Context;
use super::drawing::{Attributes, SAMPLES, drawing_buffer_size};

/// `RGB8`, the format of a drawing buffer without alpha.
const RGB8: u32 = 0x8051;

/// The storage that the page chose for the drawing buffer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DrawingStorage {
    /// The color format of a drawing buffer with alpha.
    format: RenderbufferFormat,
    /// The size comes from `drawingBufferStorage`, not from the canvas.
    explicit: bool,
    /// The size of the canvas that the context saw last.
    canvas: (u32, u32),
}

impl DrawingStorage {
    /// The storage of a new context of a canvas of `canvas` pixels.
    pub(crate) fn new(canvas: (u32, u32)) -> DrawingStorage {
        DrawingStorage {
            format: RenderbufferFormat::Rgba8,
            explicit: false,
            canvas,
        }
    }

    /// The canvas has the size `canvas` now. True if the drawing buffer
    /// stays as it is: the page gave it a size and the canvas has the size
    /// that it had (Chromium does not resize then).
    pub(crate) fn keeps(&mut self, canvas: (u32, u32)) -> bool {
        let same = self.canvas == canvas;
        self.canvas = canvas;
        if same && self.explicit {
            return true;
        }
        self.explicit = false;
        false
    }
}

/// The bytes of one pixel of a drawing buffer with the color `format`: an
/// `RGBA16F` color buffer and its resolve target take 8 bytes, not 4.
fn pixel_bytes(attributes: &Attributes, format: RenderbufferFormat) -> u64 {
    let wide = if format == RenderbufferFormat::Rgba16f {
        let samples = if attributes.antialias {
            u64::from(SAMPLES) + 1
        } else {
            1
        };
        4 * samples
    } else {
        0
    };
    attributes.bytes_per_pixel() + wide
}

impl Context {
    /// The bytes of one pixel of the drawing buffer (ADR 0060 section 6).
    pub(super) fn drawing_pixel_bytes(&self) -> u64 {
        pixel_bytes(&self.attributes, self.drawing.format)
    }

    /// The sized format of the color buffer of the drawing buffer: its
    /// enum and its entry of the format table.
    pub(super) fn drawing_color_format(&self) -> (u32, SizedFormat) {
        if !self.attributes.alpha {
            return (RGB8, SizedFormat::Rgb8);
        }
        let sized = match self.drawing.format {
            RenderbufferFormat::Srgb8Alpha8 => SizedFormat::Srgb8Alpha8,
            RenderbufferFormat::Rgba16f => SizedFormat::Rgba16f,
            _ => SizedFormat::Rgba8,
        };
        (self.drawing.format.gl(), sized)
    }

    /// `drawingBufferWidth` and `drawingBufferHeight`: 0 on a lost context
    /// (measured in Chromium).
    pub(crate) fn drawing_buffer_size(&mut self) -> (u32, u32) {
        if self.live() { self.size() } else { (0, 0) }
    }

    /// `drawingBufferFormat`: 0 on a lost context (as its size).
    pub(crate) fn drawing_buffer_format(&mut self) -> u32 {
        if self.live() {
            self.drawing_color_format().0
        } else {
            0
        }
    }

    /// The format of `drawingBufferStorage` for the enum `format`, if the
    /// context takes it. A WebGL 1 context takes `SRGB8_ALPHA8` only with
    /// `EXT_sRGB` (the WebGL specification; Chromium, measured: probe
    /// case `webgl1-newer`).
    fn storage_format(&self, format: u32) -> Option<RenderbufferFormat> {
        let float = self.extensions.has(Extension::ColorBufferHalfFloat)
            || self.extensions.has(Extension::ColorBufferFloat);
        match RenderbufferFormat::from_gl(format)? {
            RenderbufferFormat::Rgba16f if !float => None,
            RenderbufferFormat::Srgb8Alpha8 if self.lacks(super::webgl1::Extension::Srgb) => None,
            format if swb_gpu_ipc::DRAWING_FORMATS.contains(&format) => Some(format),
            _ => None,
        }
    }

    /// `drawingBufferStorage(sizedFormat, width, height)`; see the module
    /// docs. A buffer that the page's memory or the area bound does not
    /// hold becomes smaller, as at a resize of the canvas: WebGL 1.0 §2.2
    /// does not promise the size that a page asks for, and the conformance
    /// suite wants no error for the largest size. When not even one pixel
    /// fits, the call is `OUT_OF_MEMORY` and the old buffer stays.
    pub(crate) fn drawing_buffer_storage(&mut self, format: u32, width: u32, height: u32) {
        if !self.live() {
            return;
        }
        let max = self.limits.viewport_dims();
        if width == 0 || height == 0 || width > max[0] || height > max[1] {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        if !self.attributes.alpha {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        let Some(format) = self.storage_format(format) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        let per_pixel = pixel_bytes(&self.attributes, format);
        let old = self.drawing_bytes();
        let budget = self.page.available().saturating_add(old);
        let Some(size) = drawing_buffer_size((width, height), max, per_pixel, budget) else {
            self.error(ErrorCode::OutOfMemory);
            return;
        };
        let new = u64::from(size.0) * u64::from(size.1) * per_pixel;
        self.page.refund(&self.shared, old, old);
        if !self.page.charge(&self.shared, new, new) {
            let _ = self.page.charge(&self.shared, old, old);
            self.error(ErrorCode::OutOfMemory);
            return;
        }
        if format != self.drawing.format {
            // The record goes after a resize that still waits, and before
            // the one of this call, which makes the buffers of the format.
            self.record(&Command::Ext(ExtCommand::DrawingFormat { format }));
            self.drawing.format = format;
        }
        self.drawing.explicit = true;
        self.new_drawing_buffer(size);
    }

    /// The drawing buffer is cleared for a new `drawingBufferColorSpace`
    /// (measured in Chromium: a set of the value that the attribute has
    /// clears nothing).
    pub(crate) fn color_space_changed(&mut self) {
        if self.live() {
            self.new_drawing_buffer(self.size());
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::super::context::Param;
    use super::super::drawing::MAX_AREA;
    use super::super::tests::{context, context_on, error, page};
    use super::{Attributes, DrawingStorage, RenderbufferFormat, pixel_bytes};

    const RGBA8: u32 = 0x8058;
    const RGB8: u32 = 0x8051;
    const SRGB8_ALPHA8: u32 = 0x8C43;
    const RGBA16F: u32 = 0x881A;
    const RGBA32F: u32 = 0x8814;
    const VIEWPORT: u32 = 0x0BA2;
    const INVALID_ENUM: u32 = 0x0500;
    const INVALID_VALUE: u32 = 0x0501;
    const INVALID_OPERATION: u32 = 0x0502;
    const OUT_OF_MEMORY: u32 = 0x0505;

    #[test]
    fn a_float_buffer_costs_more() {
        let attributes = Attributes::default();
        let plain = attributes.bytes_per_pixel();
        assert_eq!(pixel_bytes(&attributes, RenderbufferFormat::Rgba8), plain);
        assert_eq!(
            pixel_bytes(&attributes, RenderbufferFormat::Srgb8Alpha8),
            plain
        );
        // Four samples and the resolve target.
        assert_eq!(
            pixel_bytes(&attributes, RenderbufferFormat::Rgba16f),
            plain + 20
        );
        let single = Attributes {
            antialias: false,
            ..attributes
        };
        let wide = pixel_bytes(&single, RenderbufferFormat::Rgba16f);
        assert_eq!(wide, single.bytes_per_pixel() + 4);
    }

    #[test]
    fn a_chosen_size_stays_until_the_canvas_changes() {
        let mut storage = DrawingStorage::new((16, 8));
        // Without a chosen size every call of the canvas resizes.
        assert!(!storage.keeps((16, 8)));
        storage.explicit = true;
        assert!(storage.keeps((16, 8)));
        assert!(!storage.keeps((20, 8)));
        assert!(!storage.explicit);
        assert!(!storage.keeps((20, 8)));
    }

    /// Probe case `storage`: the size, then the alpha of the context, then
    /// the format.
    #[test]
    fn the_checks_have_chromiums_order() {
        let (mut gl, _) = context();
        for (format, size, want) in [
            (RGBA8, (0, 4), INVALID_VALUE),
            (RGBA8, (4, 0), INVALID_VALUE),
            (RGBA8, (16385, 4), INVALID_VALUE),
            (0x1234, (0, 0), INVALID_VALUE),
            (0x1234, (4, 4), INVALID_ENUM),
            (RGB8, (4, 4), INVALID_ENUM),
            (RGBA32F, (4, 4), INVALID_ENUM),
            (RGBA16F, (4, 4), INVALID_ENUM),
        ] {
            gl.drawing_buffer_storage(format, size.0, size.1);
            assert_eq!(error(&mut gl), want, "{format:#x} {size:?}");
            assert_eq!(gl.size(), (64, 64));
            assert_eq!(gl.drawing_buffer_format(), RGBA8);
        }
        assert!(gl.enable_extension("EXT_color_buffer_half_float").is_some());
        gl.drawing_buffer_storage(RGBA16F, 4, 4);
        assert_eq!(error(&mut gl), 0);
        assert_eq!(gl.drawing_buffer_format(), RGBA16F);
        gl.drawing_buffer_storage(RGBA32F, 4, 4);
        assert_eq!(error(&mut gl), INVALID_ENUM);

        let (page, _) = page();
        let attributes = Attributes {
            alpha: false,
            ..Attributes::default()
        };
        let mut opaque = context_on(&page, (16, 8), attributes);
        assert_eq!(opaque.drawing_buffer_format(), RGB8);
        for (format, size, want) in [
            (RGBA8, (4, 4), INVALID_OPERATION),
            (SRGB8_ALPHA8, (4, 4), INVALID_OPERATION),
            (0x1234, (4, 4), INVALID_OPERATION),
            (RGBA8, (0, 0), INVALID_VALUE),
        ] {
            opaque.drawing_buffer_storage(format, size.0, size.1);
            assert_eq!(error(&mut opaque), want, "{format:#x} {size:?}");
        }
        assert_eq!(opaque.size(), (16, 8));
    }

    #[test]
    fn storage_gives_a_size_and_a_format_and_keeps_the_viewport() {
        let (mut gl, recorder) = context();
        let id = recorder.borrow().contexts[0].0;
        gl.drawing_buffer_storage(SRGB8_ALPHA8, 4, 6);
        assert_eq!(error(&mut gl), 0);
        assert_eq!(gl.drawing_buffer_size(), (4, 6));
        assert_eq!(gl.drawing_buffer_format(), SRGB8_ALPHA8);
        assert_eq!(
            gl.parameter(VIEWPORT),
            Param::Int32Array(vec![0, 0, 64, 64])
        );
        // The format goes at once, the size with the next record.
        let records = recorder.borrow().commands_of(id);
        assert!(
            records.last().unwrap().contains("DrawingFormat"),
            "{records:?}"
        );
        assert_eq!(recorder.borrow().contexts[0], (id, 64, 64));
        gl.depth_mask(false);
        assert_eq!(recorder.borrow().contexts[0], (id, 4, 6));
        // The same format is no new record; the buffer is new all the same.
        let before = recorder.borrow().commands_of(id).len();
        gl.drawing_buffer_storage(SRGB8_ALPHA8, 4, 6);
        assert_eq!(recorder.borrow().commands_of(id).len(), before);
        assert!(gl.shared.resize_pending.get());
        // The canvas with the size that it had changes nothing; a new size
        // of the canvas is the size of the buffer, in the format of before.
        gl.resize((64, 64));
        assert_eq!(gl.drawing_buffer_size(), (4, 6));
        gl.resize((20, 8));
        assert_eq!(gl.drawing_buffer_size(), (20, 8));
        assert_eq!(gl.drawing_buffer_format(), SRGB8_ALPHA8);
        gl.resize((20, 8));
        assert_eq!(gl.drawing_buffer_size(), (20, 8));
    }

    #[test]
    fn storage_is_charged_to_the_page() {
        let (page, _) = page();
        let attributes = Attributes {
            antialias: false,
            depth: false,
            ..Attributes::default()
        };
        let mut gl = context_on(&page, (16, 16), attributes);
        let per_pixel = attributes.bytes_per_pixel();
        assert_eq!(page.bytes(), 256 * per_pixel);
        gl.drawing_buffer_storage(RGBA8, 1024, 1024);
        assert_eq!(page.bytes(), (1 << 20) * per_pixel);
        assert!(gl.enable_extension("EXT_color_buffer_float").is_some());
        gl.drawing_buffer_storage(RGBA16F, 1024, 1024);
        assert_eq!(page.bytes(), (1 << 20) * (per_pixel + 4));
        // 2^28 pixels are over the area of a drawing buffer: the buffer is
        // smaller, with the same shape, and no error (WebGL 1.0 §2.2).
        gl.drawing_buffer_storage(RGBA8, 16384, 16384);
        assert_eq!(error(&mut gl), 0);
        let (width, height) = gl.drawing_buffer_size();
        assert_eq!(width, height);
        let area = u64::from(width) * u64::from(height);
        assert!(area <= MAX_AREA && area > MAX_AREA / 2, "{width}");
        assert_eq!(gl.drawing_buffer_format(), RGBA8);
        assert_eq!(page.bytes(), area * per_pixel);
        gl.resize((2, 2));
        assert_eq!(page.bytes(), 4 * per_pixel);
    }

    #[test]
    fn storage_that_the_page_cannot_pay_is_smaller() {
        let (page, _) = page();
        let attributes = Attributes {
            antialias: false,
            depth: false,
            ..Attributes::default()
        };
        let mut gl = context_on(&page, (1, 1), attributes);
        let per_pixel = attributes.bytes_per_pixel();
        // Something else takes the page's memory, but for 99 pixels of a
        // drawing buffer; the old buffer of one pixel counts as free.
        let rest = page.available() - 99 * per_pixel;
        assert!(page.charge(&gl.shared, rest, rest));
        gl.drawing_buffer_storage(RGBA8, 1000, 10);
        assert_eq!(error(&mut gl), 0);
        assert_eq!(gl.drawing_buffer_size(), (100, 1));
        // Not even one pixel of a float buffer fits: the old buffer stays.
        let rest = page.available();
        assert!(page.charge(&gl.shared, rest, rest));
        gl.drawing_buffer_storage(RGBA8, 1, 1);
        assert_eq!(error(&mut gl), 0);
        let rest = page.available();
        assert!(page.charge(&gl.shared, rest, rest));
        assert!(gl.enable_extension("EXT_color_buffer_float").is_some());
        gl.drawing_buffer_storage(RGBA16F, 4, 4);
        assert_eq!(error(&mut gl), OUT_OF_MEMORY);
        assert_eq!(gl.drawing_buffer_size(), (1, 1));
        assert_eq!(gl.drawing_buffer_format(), RGBA8);
    }

    #[test]
    fn a_new_color_space_gives_a_new_buffer() {
        let (mut gl, recorder) = context();
        gl.depth_mask(false);
        assert!(!gl.shared.resize_pending.get());
        gl.color_space_changed();
        assert!(gl.shared.resize_pending.get());
        assert_eq!(gl.drawing_buffer_size(), (64, 64));
        let id = recorder.borrow().contexts[0].0;
        gl.depth_mask(true);
        assert_eq!(recorder.borrow().contexts[0], (id, 64, 64));
    }

    #[test]
    fn a_lost_context_has_no_size_and_takes_no_storage() {
        let (mut gl, _) = context();
        gl.shared.lost.set(true);
        gl.drawing_buffer_storage(RGBA8, 4, 6);
        assert_eq!(gl.drawing_buffer_size(), (0, 0));
        assert_eq!(gl.drawing_buffer_format(), 0);
        gl.color_space_changed();
        assert!(!gl.shared.resize_pending.get());
    }
}
