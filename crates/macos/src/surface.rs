//! The pixels of a window, in shared memory that the window server reads
//! (`IOSurface`).
//!
//! A [`Surface`] owns up to [`MAX_BUFFERS`] buffers of the window's size and
//! one layer over the window's view. A frame goes into a buffer that the
//! window server does not read (the oldest one if it reads all of them: that
//! frame may tear), and becomes the contents of the layer. Each
//! buffer knows the rows that changed since it was last shown, so a frame
//! writes only those.
//!
//! The buffers are tagged as sRGB. The window server converts the colors to
//! those of the display on the GPU. (An image in the color space of the
//! device makes Core Animation convert every frame on the CPU: 12 ms for a
//! window of 2560 x 1720 pixels.)

use std::ops::Range;
use std::ptr;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObject};
use objc2::{MainThreadMarker, msg_send};
use objc2_core_foundation::{
    CFDictionary, CFNumber, CFRetained, CFString, CFType, CGPoint, CGRect, CGSize,
};
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceSRGB};
use objc2_io_surface::{
    IOSurfaceLockOptions, IOSurfaceRef, kIOSurfaceBytesPerElement, kIOSurfaceColorSpace,
    kIOSurfaceHeight, kIOSurfacePixelFormat, kIOSurfaceWidth,
};
use objc2_quartz_core::{CALayer, CATransaction, kCAGravityTopLeft};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// The most buffers of a window: one on the screen, one that waits for the
/// next refresh, one to draw into.
const MAX_BUFFERS: usize = 3;

/// `kCVPixelFormatType_32BGRA`: a little-endian `u32` is `0xAARRGGBB`.
const BGRA: i32 = i32::from_be_bytes(*b"BGRA");

/// Why a window has no surface or shows no frame.
#[derive(Debug, thiserror::Error)]
pub enum SurfaceError {
    /// The caller is not the main thread.
    #[error("the window is only usable from the main thread")]
    NotMainThread,
    /// The window has no `AppKit` view.
    #[error("the window has no view")]
    NoView,
    /// The system gave no buffer of this size.
    #[error("no buffer of {0} x {1} pixels")]
    NoBuffer(u32, u32),
}

/// One buffer of a window.
struct Buffer {
    pixels: CFRetained<IOSurfaceRef>,
    /// The rows that changed since the buffer was last written (`None`: it
    /// holds no frame yet).
    stale: Option<Vec<Range<usize>>>,
}

/// The memory of a frame to draw.
pub struct Frame<'a> {
    /// The pixels, `0xFFRRGGBB`, `stride` for each row.
    pub pixels: &'a mut [u32],
    /// The distance between two rows, in pixels (at least the width).
    pub stride: usize,
    /// The rows to write: the others hold the current frame (`None`: all).
    pub rows: Option<&'a [Range<usize>]>,
}

/// The surface of a window.
pub struct Surface {
    root: Retained<CALayer>,
    layer: Retained<CALayer>,
    color_space: Option<CFRetained<CFType>>,
    size: (u32, u32),
    /// The buffers, the one that was shown last at the end.
    buffers: Vec<Buffer>,
    main_thread: MainThreadMarker,
}

impl std::fmt::Debug for Surface {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Surface")
            .field("size", &self.size)
            .field("buffers", &self.buffers.len())
            .finish_non_exhaustive()
    }
}

impl Surface {
    /// Puts a layer over the view of `window`. Drop it before the window.
    pub fn new(window: &impl HasWindowHandle) -> Result<Surface, SurfaceError> {
        let main_thread = MainThreadMarker::new().ok_or(SurfaceError::NotMainThread)?;
        let handle = window.window_handle().map_err(|_| SurfaceError::NoView)?;
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return Err(SurfaceError::NoView);
        };
        // SAFETY: an `AppKit` window handle holds a valid `NSView`, which lives
        // as long as the borrow of the window; this is the main thread.
        let view: &NSObject = unsafe { handle.ns_view.cast().as_ref() };
        // SAFETY: `-[NSView setWantsLayer:]` takes a `BOOL`.
        let () = unsafe { msg_send![view, setWantsLayer: Bool::YES] };
        // SAFETY: `-[NSView layer]` returns a `CALayer` or nil.
        let root: Option<Retained<CALayer>> = unsafe { msg_send![view, layer] };
        let root = root.ok_or(SurfaceError::NoView)?;
        // A layer of our own: AppKit controls the contents of the view's.
        let layer = CALayer::new();
        layer.setAnchorPoint(CGPoint::new(0.0, 0.0));
        layer.setOpaque(true);
        // SAFETY: a constant of the framework.
        layer.setContentsGravity(unsafe { kCAGravityTopLeft });
        root.addSublayer(&layer);
        Ok(Surface {
            root,
            layer,
            color_space: srgb(),
            size: (0, 0),
            buffers: Vec::new(),
            main_thread,
        })
    }

    /// Shows a frame of `size` device pixels. `changed` are the rows that
    /// differ from the last frame (`None`: all may). `draw` writes the rows
    /// that it is asked for.
    pub fn present(
        &mut self,
        size: (u32, u32),
        changed: Option<&[Range<usize>]>,
        draw: impl FnOnce(Frame<'_>),
    ) -> Result<(), SurfaceError> {
        if size != self.size {
            self.buffers.clear();
            self.size = size;
        }
        for buffer in &mut self.buffers {
            match changed {
                Some(rows) => {
                    if let Some(stale) = &mut buffer.stale {
                        merge(stale, rows);
                    }
                }
                None => buffer.stale = None,
            }
        }
        let mut buffer = self.take_buffer()?;
        write(&buffer.pixels, size, buffer.stale.as_deref(), draw)?;
        buffer.stale = Some(Vec::new());
        self.show(&buffer.pixels);
        self.buffers.push(buffer);
        Ok(())
    }

    /// A buffer that is not on the screen: a free one, a new one, or the one
    /// that was shown first. Never the last one, because a layer does not
    /// look at equal contents again.
    fn take_buffer(&mut self) -> Result<Buffer, SurfaceError> {
        let older = self.buffers.len().saturating_sub(1);
        let free = self.buffers[..older]
            .iter()
            .position(|b| !b.pixels.is_in_use());
        match free {
            Some(k) => Ok(self.buffers.remove(k)),
            None if self.buffers.len() < MAX_BUFFERS => Ok(Buffer {
                pixels: new_buffer(self.size, self.color_space.as_deref())
                    .ok_or(SurfaceError::NoBuffer(self.size.0, self.size.1))?,
                stale: None,
            }),
            None => Ok(self.buffers.remove(0)),
        }
    }

    /// Makes `pixels` the contents of the layer, without an animation.
    fn show(&self, pixels: &IOSurfaceRef) {
        let _ = self.main_thread;
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        let scale = self.root.contentsScale().max(1.0);
        self.layer.setContentsScale(scale);
        let (width, height) = (f64::from(self.size.0), f64::from(self.size.1));
        self.layer.setBounds(CGRect::new(
            CGPoint::new(0.0, 0.0),
            CGSize::new(width / scale, height / scale),
        ));
        let contents: &AnyObject = pixels.as_ref();
        // SAFETY: an `IOSurface` is a valid type for the contents of a layer.
        unsafe { self.layer.setContents(Some(contents)) };
        CATransaction::commit();
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.layer.removeFromSuperlayer();
    }
}

/// The description of sRGB that a buffer carries.
fn srgb() -> Option<CFRetained<CFType>> {
    // SAFETY: a constant of the framework.
    let name = unsafe { kCGColorSpaceSRGB };
    let space = CGColorSpace::with_name(Some(name))?;
    space.property_list()
}

/// A new buffer of `size` pixels.
fn new_buffer(size: (u32, u32), color_space: Option<&CFType>) -> Option<CFRetained<IOSurfaceRef>> {
    let width = CFNumber::new_i32(i32::try_from(size.0).ok()?);
    let height = CFNumber::new_i32(i32::try_from(size.1).ok()?);
    let element = CFNumber::new_i32(4);
    let format = CFNumber::new_i32(BGRA);
    // SAFETY: constants of the framework.
    let keys: [&CFString; 4] = unsafe {
        [
            kIOSurfaceWidth,
            kIOSurfaceHeight,
            kIOSurfaceBytesPerElement,
            kIOSurfacePixelFormat,
        ]
    };
    let values: [&CFNumber; 4] = [&width, &height, &element, &format];
    let properties = CFDictionary::<CFString, CFNumber>::from_slices(&keys, &values);
    // SAFETY: the dictionary has the documented keys and types.
    let buffer = unsafe { IOSurfaceRef::new(properties.as_opaque()) }?;
    if let Some(space) = color_space {
        // SAFETY: a constant of the framework.
        let key = unsafe { kIOSurfaceColorSpace };
        // SAFETY: the value of this key is the property list of a color space.
        unsafe { buffer.set_value(key, space) };
    }
    Some(buffer)
}

/// Lets `draw` write the `rows` of `buffer`.
fn write(
    buffer: &IOSurfaceRef,
    size: (u32, u32),
    rows: Option<&[Range<usize>]>,
    draw: impl FnOnce(Frame<'_>),
) -> Result<(), SurfaceError> {
    let stride = buffer.bytes_per_row() / 4;
    let len = stride * size.1 as usize;
    if stride < size.0 as usize || buffer.alloc_size() < len * 4 {
        return Err(SurfaceError::NoBuffer(size.0, size.1));
    }
    // SAFETY: a null seed is allowed.
    let locked = unsafe { buffer.lock(IOSurfaceLockOptions::empty(), ptr::null_mut()) };
    if locked != 0 {
        return Err(SurfaceError::NoBuffer(size.0, size.1));
    }
    let base = buffer.base_address().cast::<u32>();
    // SAFETY: the locked buffer holds `len` pixels (checked above), aligned to
    // the page; nothing else of this process refers to them, and any bits are
    // valid pixels. (The window server may read them at the same time, in its
    // own mapping.)
    let pixels = unsafe { std::slice::from_raw_parts_mut(base.as_ptr(), len) };
    draw(Frame {
        pixels,
        stride,
        rows,
    });
    // SAFETY: as for `lock`, with the same options.
    unsafe { buffer.unlock(IOSurfaceLockOptions::empty(), ptr::null_mut()) };
    Ok(())
}

/// Adds the rows `new` to `rows` and joins those that touch.
fn merge(rows: &mut Vec<Range<usize>>, new: &[Range<usize>]) {
    rows.extend(new.iter().filter(|r| !r.is_empty()).cloned());
    rows.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(rows.len());
    for r in rows.drain(..) {
        match merged.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }
    *rows = merged;
}

#[cfg(test)]
#[expect(clippy::single_range_in_vec_init, reason = "lists of ranges")]
mod tests {
    use super::*;

    #[test]
    fn rows_that_touch_are_joined() {
        let mut rows = vec![0..2, 10..12];
        merge(&mut rows, &[2..4, 11..20, 30..30]);
        assert_eq!(rows, [0..4, 10..20]);
        merge(&mut rows, &[]);
        assert_eq!(rows, [0..4, 10..20]);
        merge(&mut rows, &[4..10]);
        assert_eq!(rows, [0..20]);
    }

    #[test]
    fn a_buffer_keeps_what_was_written() {
        let size = (37, 5);
        let buffer = new_buffer(size, srgb().as_deref()).expect("a buffer");
        write(&buffer, size, None, |frame| {
            assert!(frame.stride >= 37);
            for (y, row) in frame.pixels.chunks_mut(frame.stride).enumerate() {
                row[..37].fill(0xFF00_0000 | y as u32);
            }
        })
        .expect("written");
        write(&buffer, size, Some(&[1..2]), |frame| {
            assert_eq!(frame.rows, Some(&[1..2][..]));
            assert_eq!(frame.pixels[4 * frame.stride + 36], 0xFF00_0004);
        })
        .expect("written");
        assert!(!buffer.is_in_use());
    }
}
