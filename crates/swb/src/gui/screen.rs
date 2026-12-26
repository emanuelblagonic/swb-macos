//! The window's pixels on the screen. On macOS the graphics card puts the
//! picture of the window together (`swb_macos::Compositor`, ADR 0187), or the
//! browser writes all pixels (`swb_macos::Surface`, ADR 0162) where that is not
//! possible; softbuffer everywhere else.

use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;
#[cfg(not(target_os = "macos"))]
use std::time::Duration;
use std::time::Instant;

use anyhow::Result;
use swb_engine::Page;
use winit::window::Window;

use super::compose::Composer;
use super::toolbar::Toolbar;

/// Wakes the event loop from another thread.
pub(super) type Wake = Arc<dyn Fn() + Send + Sync>;

/// What became of a frame.
pub(super) enum Frame {
    /// The window shows it.
    Shown {
        /// When the page was drawn.
        rendered: Instant,
        /// When the pixels or the picture of the window were ready.
        composed: Instant,
    },
    /// The window takes no frame now.
    #[cfg_attr(not(target_os = "macos"), expect(dead_code, reason = "macOS only"))]
    Later,
    /// The kept pixels are lost: a new [`Composer`] has to draw them all.
    #[cfg_attr(not(target_os = "macos"), expect(dead_code, reason = "macOS only"))]
    Lost,
}

#[cfg(target_os = "macos")]
pub(super) use mac::Screen;

#[cfg(target_os = "macos")]
mod mac {
    use std::sync::Arc;
    use std::time::Duration;

    use swb_macos::{Compositor, CompositorError, Surface};

    use super::super::card::{Card, frame_of};
    use super::super::compose::layers::Layers;
    use super::{Composer, Frame, Instant, NonZeroU32, Page, Rc, Result, Toolbar, Wake, Window};

    /// The graphics card is given up after so many failures.
    const MAX_FAILURES: u32 = 3;

    /// The surface of the window.
    pub(in crate::gui) struct Screen {
        window: Rc<Window>,
        wake: Wake,
        /// The time between two pictures of the display.
        refresh: Duration,
        /// `None` after no way worked.
        way: Option<Way>,
        failures: u32,
    }

    /// How the pixels get to the window.
    enum Way {
        Card(Box<OnCard>),
        Pixels(Surface),
    }

    /// What the graphics card has.
    struct OnCard {
        compositor: Compositor,
        layers: Layers,
        /// The last frame.
        frame: Option<swb_macos::Picture>,
    }

    impl Screen {
        /// `SWB_COMPOSITOR=off` in the environment leaves the graphics card out.
        /// `wake` runs when the window can take a frame again
        /// ([`Screen::ready`]).
        pub(in crate::gui) fn new(window: &Rc<Window>, wake: Wake) -> Result<Screen> {
            let off = std::env::var_os("SWB_COMPOSITOR").is_some_and(|v| v == "off");
            let refresh = Duration::from_millis(16);
            Ok(Screen {
                window: Rc::clone(window),
                way: Some(Screen::way(window, !off, &wake, refresh)?),
                wake,
                refresh,
                failures: 0,
            })
        }

        /// The display shows a picture in each `refresh`.
        pub(in crate::gui) fn set_refresh(&mut self, refresh: Duration) {
            self.refresh = refresh;
            if let Some(Way::Card(card)) = &mut self.way {
                card.compositor.set_refresh(refresh);
            }
        }

        /// True if the window can take a frame now.
        pub(in crate::gui) fn ready(&mut self) -> bool {
            match &mut self.way {
                Some(Way::Card(card)) => card.compositor.ready(),
                _ => true,
            }
        }

        fn way(window: &Window, card: bool, wake: &Wake, refresh: Duration) -> Result<Way> {
            if card {
                let wake = Arc::clone(wake);
                match Compositor::new(window, Box::new(move || wake())) {
                    Ok(mut compositor) => {
                        compositor.set_refresh(refresh);
                        return Ok(Way::Card(Box::new(OnCard {
                            compositor,
                            layers: Layers::default(),
                            frame: None,
                        })));
                    }
                    Err(e) => log::warn!("the window is drawn without the graphics card: {e}"),
                }
            }
            Ok(Way::Pixels(Surface::new(window)?))
        }

        /// Draws a frame of the page and the toolbar and shows it.
        pub(in crate::gui) fn present(
            &mut self,
            window: &Window,
            (width, height): (NonZeroU32, NonZeroU32),
            composer: &mut Composer,
            (page, toolbar): (&mut Page, &Toolbar),
        ) -> Result<Frame> {
            let card = match &mut self.way {
                None => anyhow::bail!("the window has no surface"),
                Some(Way::Card(card)) => card,
                Some(Way::Pixels(surface)) => {
                    let rendered = composer.compose(page, toolbar);
                    let changed = composer.take_changed_rows();
                    window.pre_present_notify();
                    let size = (width.get(), height.get());
                    let mut composed = Instant::now();
                    surface.present(size, changed.as_deref(), |frame| {
                        composer.write_buffer(frame.pixels, frame.stride, frame.rows);
                        composed = Instant::now();
                    })?;
                    return Ok(Frame::Shown { rendered, composed });
                }
            };
            let mut textures = Card(&mut card.compositor);
            let (picture, rendered) =
                composer.compose_layers(&mut card.layers, &mut textures, page, toolbar);
            let frame = card.frame.insert(frame_of(&picture));
            let composed = Instant::now();
            window.pre_present_notify();
            match card.compositor.present(frame) {
                Ok(()) => Ok(Frame::Shown { rendered, composed }),
                Err(CompositorError::Busy) => Ok(Frame::Later),
                Err(e) => {
                    self.failures += 1;
                    log::warn!("a frame failed ({} of {MAX_FAILURES}): {e}", self.failures);
                    // The layer of the old compositor goes before the new one comes.
                    let again = self.failures < MAX_FAILURES;
                    self.way = None;
                    self.way = Some(Screen::way(&self.window, again, &self.wake, self.refresh)?);
                    Ok(Frame::Lost)
                }
            }
        }

        /// The pixels of the last frame as the graphics card draws them
        /// (premultiplied RGBA8) and their size, to check a window; `None` without
        /// the graphics card.
        pub(in crate::gui) fn pixels(&mut self) -> Option<(Vec<u8>, (u32, u32))> {
            let Some(Way::Card(card)) = &mut self.way else {
                return None;
            };
            let frame = card.frame.as_ref()?;
            let pixels = card.compositor.pixels(frame);
            let pixels = pixels.inspect_err(|e| log::warn!("no pixels of the frame: {e}"));
            Some((pixels.ok()?, frame.size))
        }
    }
}

/// The surface of the window.
#[cfg(not(target_os = "macos"))]
pub(super) struct Screen(softbuffer::Surface<Rc<Window>, Rc<Window>>);

#[cfg(not(target_os = "macos"))]
impl Screen {
    pub(super) fn new(window: &Rc<Window>, _wake: Wake) -> Result<Screen> {
        let context = softbuffer::Context::new(Rc::clone(window))
            .map_err(|e| anyhow::anyhow!("no graphics context: {e}"))?;
        softbuffer::Surface::new(&context, Rc::clone(window))
            .map(Screen)
            .map_err(|e| anyhow::anyhow!("no surface: {e}"))
    }

    #[allow(clippy::unused_self, reason = "the same call as on macOS")]
    pub(super) fn set_refresh(&mut self, _refresh: Duration) {}

    #[allow(clippy::unused_self, reason = "the same call as on macOS")]
    pub(super) fn ready(&mut self) -> bool {
        true
    }

    /// Draws a frame of the page and the toolbar and shows it.
    pub(super) fn present(
        &mut self,
        window: &Window,
        (width, height): (NonZeroU32, NonZeroU32),
        composer: &mut Composer,
        (page, toolbar): (&mut Page, &Toolbar),
    ) -> Result<Frame> {
        let rendered = composer.compose(page, toolbar);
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
        let composed = Instant::now();
        // The compositor's frame callback paces the next frame (ADR 0040
        // section 3).
        window.pre_present_notify();
        match changed {
            Some(rows) => buffer.present_with_damage(&damage_rects(&rows, width)),
            None => buffer.present(),
        }
        .map_err(|e| anyhow::anyhow!("present failed: {e}"))?;
        Ok(Frame::Shown { rendered, composed })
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
