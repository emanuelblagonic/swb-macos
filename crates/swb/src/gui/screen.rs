//! The window's pixels on the screen: `swb_macos::Surface` on macOS (ADR
//! 0062), softbuffer everywhere else.

use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::Instant;

use anyhow::Result;
use winit::window::Window;

use super::compose::Composer;

/// The surface of the window.
#[cfg(target_os = "macos")]
pub(super) struct Screen(swb_macos::Surface);

#[cfg(target_os = "macos")]
impl Screen {
    pub(super) fn new(window: &Rc<Window>) -> Result<Screen> {
        Ok(Screen(swb_macos::Surface::new(window)?))
    }

    /// Shows the frame that `composer` holds. Returns the time at which its
    /// pixels were written.
    pub(super) fn present(
        &mut self,
        window: &Window,
        (width, height): (NonZeroU32, NonZeroU32),
        composer: &mut Composer,
    ) -> Result<Instant> {
        let changed = composer.take_changed_rows();
        window.pre_present_notify();
        let size = (width.get(), height.get());
        let mut written = Instant::now();
        self.0.present(size, changed.as_deref(), |frame| {
            composer.write_buffer(frame.pixels, frame.stride, frame.rows);
            written = Instant::now();
        })?;
        Ok(written)
    }
}

/// The surface of the window.
#[cfg(not(target_os = "macos"))]
pub(super) struct Screen(softbuffer::Surface<Rc<Window>, Rc<Window>>);

#[cfg(not(target_os = "macos"))]
impl Screen {
    pub(super) fn new(window: &Rc<Window>) -> Result<Screen> {
        let context = softbuffer::Context::new(Rc::clone(window))
            .map_err(|e| anyhow::anyhow!("no graphics context: {e}"))?;
        softbuffer::Surface::new(&context, Rc::clone(window))
            .map(Screen)
            .map_err(|e| anyhow::anyhow!("no surface: {e}"))
    }

    /// Shows the frame that `composer` holds. Returns the time at which its
    /// pixels were written.
    pub(super) fn present(
        &mut self,
        window: &Window,
        (width, height): (NonZeroU32, NonZeroU32),
        composer: &mut Composer,
    ) -> Result<Instant> {
        self.0
            .resize(width, height)
            .map_err(|e| anyhow::anyhow!("resize failed: {e}"))?;
        let mut buffer = self
            .0
            .buffer_mut()
            .map_err(|e| anyhow::anyhow!("buffer failed: {e}"))?;
        // A buffer that holds the last frame (age 1) gets only the rows that
        // changed; any other gets every pixel.
        let changed = composer.take_changed_rows().filter(|_| buffer.age() == 1);
        composer.write_buffer(&mut buffer, width.get() as usize, changed.as_deref());
        let written = Instant::now();
        // The compositor's frame callback paces the next frame (ADR 0040
        // section 3).
        window.pre_present_notify();
        match changed {
            Some(rows) => buffer.present_with_damage(&damage_rects(&rows, width)),
            None => buffer.present(),
        }
        .map_err(|e| anyhow::anyhow!("present failed: {e}"))?;
        Ok(written)
    }
}

/// The window rows `rows` as rectangles of the window's width `width`, for
/// `present_with_damage`.
#[cfg(not(target_os = "macos"))]
fn damage_rects(rows: &[std::ops::Range<usize>], width: NonZeroU32) -> Vec<softbuffer::Rect> {
    rows.iter()
        .filter_map(|r| {
            let height = NonZeroU32::new(u32::try_from(r.len()).ok()?)?;
            Some(softbuffer::Rect {
                x: 0,
                y: u32::try_from(r.start).ok()?,
                width,
                height,
            })
        })
        .collect()
}
