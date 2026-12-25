//! The image sources of the texture uploads that live in other parts of
//! the crate (WebGL 2 §5.14.8): a 2D canvas element, an `OffscreenCanvas`
//! with a 2D context and an `ImageData`, each as a size and a handle to read the region of an upload from, so that no
//! pixels are copied before the region is known. `texture_bindings.rs` reads
//! them.

use std::cell::RefCell;
use std::rc::Rc;

use swb_canvas::Canvas;
use swb_dom::NodeId;
use swb_js::{Gc, Object, Runtime};

use crate::bindings::{self as b, Exception};
use crate::state::dom;

/// A 2D canvas element as a texture source (WebGL 2 §5.14.8): its size and
/// a handle to read the region of an upload from (no pixels are copied
/// before the region is known). A canvas without a 2D context is
/// transparent black.
pub(crate) struct CanvasSource {
    /// The width in pixels.
    pub(crate) width: u32,
    /// The height in pixels.
    pub(crate) height: u32,
    canvas: Option<Rc<RefCell<Canvas>>>,
}

impl CanvasSource {
    /// The RGBA pixels of the window `[x0, y0, x1, y1)` (clipped to the
    /// canvas), rows top first, premultiplied or straight.
    pub(crate) fn read(&self, window: [u32; 4], premultiplied: bool) -> b::Result<Vec<u8>> {
        let [x0, y0, x1, y1] = window;
        let (w, h) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
        let bytes = w as usize * h as usize * 4;
        let Some(canvas) = &self.canvas else {
            return Ok(vec![0; bytes]);
        };
        let canvas = canvas
            .try_borrow()
            .map_err(|_| Exception::type_error("the canvas is in use"))?;
        if !premultiplied {
            let mut out = vec![0; bytes];
            canvas.read_pixels(i64::from(x0), i64::from(y0), w, h, &mut out);
            return Ok(out);
        }
        let Some(pixmap) = canvas.snapshot() else {
            return Ok(vec![0; bytes]);
        };
        Ok(crop_rgba(pixmap.data(), pixmap.width(), [x0, y0, x1, y1]))
    }
}

/// The window `[x0, y0, x1, y1)` of RGBA pixels `width` wide; a part outside
/// `data` stays transparent black.
pub(crate) fn crop_rgba(data: &[u8], width: u32, window: [u32; 4]) -> Vec<u8> {
    let [x0, y0, x1, y1] = window;
    let (w, h) = (
        x1.saturating_sub(x0) as usize,
        y1.saturating_sub(y0) as usize,
    );
    let mut out = Vec::with_capacity(w * h * 4);
    for y in y0 as usize..y0 as usize + h {
        let start = (y * width as usize + x0 as usize) * 4;
        match data.get(start..start + w * 4) {
            Some(row) => out.extend_from_slice(row),
            None => out.resize(out.len() + w * 4, 0),
        }
    }
    out
}

/// The canvas element `node` as a texture source. A canvas that is not
/// origin-clean is a `SecurityError` (WebGL 1 §5.14.8).
pub(crate) fn canvas_source(rt: &mut Runtime, node: NodeId) -> b::Result<CanvasSource> {
    let (w, h) = dom(rt)?
        .element(node)
        .map_or((300, 150), swb_dom::canvas_size);
    let canvas = crate::canvas_offscreen::element_canvas(rt, node)?;
    let Some(canvas) = canvas else {
        return Ok(CanvasSource {
            width: w,
            height: h,
            canvas: None,
        });
    };
    let (width, height) = {
        let c = canvas
            .try_borrow()
            .map_err(|_| Exception::type_error("the canvas is in use"))?;
        if !c.origin_clean() {
            return Err(Exception::security(
                "The canvas has been tainted by cross-origin data.",
            ));
        }
        (c.width(), c.height())
    };
    Ok(CanvasSource {
        width,
        height,
        canvas: Some(canvas),
    })
}

/// The canvas of an `OffscreenCanvas` with a 2D context as a texture source;
/// a canvas that is not origin-clean is a `SecurityError`.
pub(crate) fn offscreen_source(canvas: Rc<RefCell<Canvas>>) -> b::Result<CanvasSource> {
    let (width, height) = {
        let c = canvas
            .try_borrow()
            .map_err(|_| Exception::type_error("the canvas is in use"))?;
        if !c.origin_clean() {
            return Err(Exception::security(
                "The canvas has been tainted by cross-origin data.",
            ));
        }
        (c.width(), c.height())
    };
    Ok(CanvasSource {
        width,
        height,
        canvas: Some(canvas),
    })
}

/// An `ImageData` as a texture source: its size and where its bytes are, so
/// that an upload copies only its region.
pub(crate) struct DataSource {
    /// The width in pixels.
    pub(crate) width: u32,
    /// The height in pixels.
    pub(crate) height: u32,
    /// `colorSpace` is `display-p3`.
    pub(crate) display_p3: bool,
    /// The buffer and the byte offset of the first pixel.
    data: Option<(Gc<Object>, usize)>,
}

/// The texture source of `object` if it is an `ImageData`.
pub(crate) fn data_source(rt: &mut Runtime, object: Gc<Object>) -> b::Result<Option<DataSource>> {
    let Some((width, height, display_p3, data)) = crate::image_data::object_state(rt, object)
    else {
        return Ok(None);
    };
    let data = crate::image_data::view_of(rt, data)?;
    Ok(Some(DataSource {
        width,
        height,
        display_p3,
        data,
    }))
}

impl DataSource {
    /// The RGBA pixels of the window `[x0, y0, x1, y1)` (inside the image).
    /// Empty if the buffer is detached or too short.
    pub(crate) fn read(&self, rt: &mut Runtime, window: [u32; 4]) -> b::Result<Vec<u8>> {
        let [x0, y0, x1, y1] = window;
        let Some((buffer, offset)) = self.data else {
            return Ok(Vec::new());
        };
        let row = self.width as usize * 4;
        let rows = y1.saturating_sub(y0) as usize;
        let start = offset.saturating_add(y0 as usize * row);
        let span = rt.buffer_range(buffer, start, rows * row)?;
        if span.len() != rows * row {
            return Ok(Vec::new());
        }
        Ok(crop_rgba(&span, self.width, [x0, 0, x1, rows as u32]))
    }
}
