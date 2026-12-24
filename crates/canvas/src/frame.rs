//! The bitmap of a canvas whose pixels come from elsewhere: the drawing
//! buffer of a WebGL context (ADR 0060 section 4, "Present"). The context
//! gives the canvas a [`FrameSource`]; the engine asks every connected
//! canvas for its frame in two steps: [`Canvas::request_frame`] at the
//! start of a render or at the end of a rendering update (the GPU process
//! starts to copy the frame), and [`Canvas::fill_frame`] when the render
//! needs the image (it waits for the copy and writes it into the bitmap).
//! The bitmap and its snapshot are then used as for Canvas 2D (ADR 0051
//! section 6).

use std::rc::Rc;
use std::sync::Arc;

use crate::{Canvas, Pixmap, color};

/// What fills the bitmap of a canvas: the frames of a WebGL context.
pub trait FrameSource: std::fmt::Debug {
    /// Step 1 of a present: if the context drew since its last present,
    /// asks for a new frame.
    fn request(&self);
    /// Step 4: writes the frame of the last request into `canvas` (with
    /// [`Canvas::frame_pixels`]), after a wait for it. Nothing if no
    /// request is open.
    fn fill(&self, canvas: &mut Canvas);
}

impl Canvas {
    /// Sets what fills the bitmap (`None`: the canvas's own drawing).
    pub fn set_frame_source(&mut self, source: Option<Rc<dyn FrameSource>>) {
        self.frame_source = source;
    }

    /// Step 1 of a present: the frame source asks for a frame if its
    /// context drew (see [`FrameSource::request`]).
    pub fn request_frame(&self) {
        if let Some(source) = &self.frame_source {
            source.request();
        }
    }

    /// Step 4 of a present: the frame source writes the frame that it asked
    /// for into the bitmap (see [`FrameSource::fill`]).
    pub fn fill_frame(&mut self) {
        if let Some(source) = self.frame_source.clone() {
            source.fill(self);
        }
    }

    /// Marks the bitmap as changed by its frame source: the next frame
    /// takes it (and the page's frame is outdated until then).
    pub fn note_frame_change(&mut self) {
        self.note_change();
    }

    /// The premultiplied RGBA bytes of the bitmap (rows top first) for a
    /// frame source to overwrite: a fresh bitmap if a snapshot still holds
    /// the old one (its pixels are not copied). The bitmap counts as
    /// changed; the document's changed flag is not set again, so that a
    /// frame does not make the next one outdated. `None` without a bitmap.
    pub fn frame_pixels(&mut self) -> Option<&mut [u8]> {
        let bitmap = self.bitmap.as_mut()?;
        if Arc::get_mut(bitmap).is_none() {
            *bitmap = Arc::new(Pixmap::new(self.width, self.height)?);
        }
        self.changed = true;
        Arc::get_mut(bitmap).map(Pixmap::data_mut)
    }

    /// The PNG file of `pixels` (premultiplied), charged to the work budget
    /// of the canvas's document like [`Canvas::to_png`]: `toDataURL()` of a
    /// canvas whose pixels come from a frame source.
    pub fn png_of(&self, pixels: &Pixmap) -> Option<Vec<u8>> {
        crate::png::encode_pixmap(pixels, &self.budget)
    }

    /// The PNG file of `width` by `height` straight RGBA pixels, else as
    /// [`Canvas::png_of`]: a frame source whose colors are not premultiplied
    /// keeps the colors of its transparent pixels.
    pub fn png_of_straight(&self, width: u32, height: u32, pixels: &[u8]) -> Option<Vec<u8>> {
        crate::png::encode_straight(width, height, pixels, &self.budget)
    }
}

/// A bitmap of `width` x `height` premultiplied RGBA bytes (rows top
/// first); `None` for a size of 0 or bytes of another length.
pub fn pixmap_from_rgba(width: u32, height: u32, data: Vec<u8>) -> Option<Pixmap> {
    let size = tiny_skia::IntSize::from_wh(width, height)?;
    Pixmap::from_vec(data, size)
}

/// The pixels that [`premultiply_frame`] tests for opacity together.
const OPAQUE_RUN: usize = 16;

/// Makes the RGBA bytes of a frame premultiplied in place (ADR 0051
/// section 3): `premultiplied` says that they are already (WebGL's
/// `premultipliedAlpha`; a color above its alpha is cut to it), `opaque`
/// that the alpha is 1 (`alpha: false`).
pub fn premultiply_frame(data: &mut [u8], premultiplied: bool, opaque: bool) {
    // Most frames are opaque nearly everywhere: such runs stay as they are.
    for run in data.chunks_mut(OPAQUE_RUN * 4) {
        let (pixels, _) = run.as_chunks_mut::<4>();
        if pixels.iter().fold(255, |all, p| all & p[3]) == 255 {
            continue;
        }
        for pixel in pixels {
            if opaque {
                pixel[3] = 255;
            } else if premultiplied {
                let a = pixel[3];
                for c in &mut pixel[..3] {
                    *c = (*c).min(a);
                }
            } else {
                *pixel = color::premultiplied(*pixel);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DocumentCanvasState;
    use std::cell::Cell;

    #[derive(Debug, Default)]
    struct Source {
        requests: Cell<u32>,
        color: [u8; 4],
    }

    impl FrameSource for Source {
        fn request(&self) {
            self.requests.set(self.requests.get() + 1);
        }

        fn fill(&self, canvas: &mut Canvas) {
            if let Some(pixels) = canvas.frame_pixels() {
                for pixel in pixels.as_chunks_mut::<4>().0 {
                    *pixel = self.color;
                }
            }
        }
    }

    #[test]
    fn a_frame_source_fills_a_fresh_bitmap_without_the_documents_flag() {
        let budget = DocumentCanvasState::default();
        let mut canvas = Canvas::new(2, 2, false, &budget);
        assert!(budget.take_changed());
        assert!(canvas.take_changed());
        let source = Rc::new(Source {
            color: [10, 20, 30, 40],
            ..Source::default()
        });
        canvas.set_frame_source(Some(source.clone()));
        let before = canvas.snapshot().expect("a bitmap");
        canvas.request_frame();
        assert_eq!(source.requests.get(), 1);
        canvas.fill_frame();
        assert!(canvas.take_changed());
        assert!(!budget.take_changed(), "no new frame is due");
        // The snapshot keeps the old pixels; the bitmap has the new ones.
        assert_eq!(&before.data()[..4], &[0, 0, 0, 0]);
        let after = canvas.snapshot().expect("a bitmap");
        assert_eq!(&after.data()[..4], &[10, 20, 30, 40]);
        canvas.note_frame_change();
        assert!(budget.take_changed());
    }

    #[test]
    fn frames_become_premultiplied() {
        let mut data = vec![255, 0, 0, 128, 200, 100, 50, 100];
        premultiply_frame(&mut data, true, false);
        assert_eq!(data, [128, 0, 0, 128, 100, 100, 50, 100]);
        let mut data = vec![255, 0, 0, 128];
        premultiply_frame(&mut data, false, false);
        assert_eq!(data, color::premultiplied([255, 0, 0, 128]));
        let mut data = vec![255, 0, 0, 128];
        premultiply_frame(&mut data, false, true);
        assert_eq!(data, [255, 0, 0, 255]);
        // Opaque runs around one pixel that is not opaque.
        for at in [0, 15, 16, 39] {
            let mut data = [200, 100, 50, 255].repeat(40);
            data[at * 4 + 3] = 90;
            let mut expected = data.clone();
            expected[at * 4..at * 4 + 4].copy_from_slice(&[90, 90, 50, 90]);
            premultiply_frame(&mut data, true, false);
            assert_eq!(data, expected);
        }
        assert!(pixmap_from_rgba(1, 1, vec![0; 3]).is_none());
        assert!(pixmap_from_rgba(0, 1, Vec::new()).is_none());
        assert!(pixmap_from_rgba(1, 1, vec![0; 4]).is_some());
    }
}
