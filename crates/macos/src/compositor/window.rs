//! The layer of a window that shows the frames of the compositor.
//!
//! `-[CAMetalLayer nextDrawable]` blocks for up to a second when the window
//! server holds all drawables (a window that is not on the screen, for example,
//! or one that already has the next frames). So a thread of its own calls it, as
//! soon as a frame is on its way, and tells the browser when the drawable of the
//! next frame is there ([`Window::ready`]). A frame that is drawn before that waits
//! only a short time.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{Bool, NSObject, ProtocolObject};
use objc2::{MainThreadMarker, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceSRGB};
use objc2_metal::{MTLCommandBuffer, MTLDrawable, MTLTexture};
use objc2_quartz_core::{CALayer, CAMetalDrawable, CAMetalLayer, CATransaction, kCAGravityTopLeft};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::CompositorError;
use super::gpu::{Commands, Device, TARGET_FORMAT};

/// How long a frame waits for a drawable: more than a refresh of a display of
/// 30 Hz, the slowest in use.
const PATIENCE: Duration = Duration::from_millis(50);

/// How long the thread rests when the system had no drawable, which can also
/// happen at once.
const REST: Duration = Duration::from_millis(100);

/// How long it waits when the last frame has already waited in vain.
const NO_PATIENCE: Duration = Duration::from_millis(1);

pub(super) type Drawable = Retained<ProtocolObject<dyn CAMetalDrawable>>;

/// An object that goes to another thread.
struct Sent<T>(T);

// SAFETY: only used for a `CAMetalLayer`, whose `nextDrawable` may be called
// from any thread (Apple's documentation shows render threads), and for the
// drawables that it returns, which one thread gives to the other.
unsafe impl Send for Sent<Retained<CAMetalLayer>> {}
// SAFETY: see above.
unsafe impl Send for Sent<Drawable> {}

impl<T> Sent<T> {
    fn open(self) -> T {
        self.0
    }
}

/// The layer over the view of a window.
pub(super) struct Window {
    root: Retained<CALayer>,
    layer: Retained<CAMetalLayer>,
    /// The size of the drawables that the layer makes.
    drawable_size: (u32, u32),
    /// The size and scale of the frame that was shown last.
    shown: Option<((u32, u32), f64)>,
    drawables: Drawables,
    _main_thread: MainThreadMarker,
}

impl Window {
    /// Puts a layer over the view of `window`.
    pub(super) fn new(
        window: &impl HasWindowHandle,
        device: &Device,
        wake: Box<dyn Fn() + Send>,
    ) -> Result<Window, CompositorError> {
        let main_thread = MainThreadMarker::new().ok_or(CompositorError::NotMainThread)?;
        let handle = window
            .window_handle()
            .map_err(|_| CompositorError::NoView)?;
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return Err(CompositorError::NoView);
        };
        // SAFETY: an `AppKit` window handle holds a valid `NSView`, which lives
        // as long as the borrow of the window; this is the main thread.
        let view: &NSObject = unsafe { handle.ns_view.cast().as_ref() };
        // SAFETY: `-[NSView setWantsLayer:]` takes a `BOOL`.
        let () = unsafe { msg_send![view, setWantsLayer: Bool::YES] };
        // SAFETY: `-[NSView layer]` returns a `CALayer` or nil.
        let root: Option<Retained<CALayer>> = unsafe { msg_send![view, layer] };
        let root = root.ok_or(CompositorError::NoView)?;
        let layer = new_layer(device);
        let drawables = Drawables::new(layer.clone(), wake)?;
        root.addSublayer(&layer);
        Ok(Window {
            root,
            layer,
            drawable_size: (0, 0),
            shown: None,
            drawables,
            _main_thread: main_thread,
        })
    }

    /// Fewer frames wait for a slow display, where each one is a long delay
    /// between the user's input and what they see.
    pub(super) fn set_refresh(&mut self, interval: Duration) {
        let slow = interval > Duration::from_millis(20);
        self.layer.setMaximumDrawableCount(if slow { 2 } else { 3 });
    }

    /// True if a frame can be drawn without waiting. If not, `wake` runs when it
    /// can.
    pub(super) fn ready(&mut self) -> bool {
        // The layer has no size before the first frame.
        self.shown.is_none() || self.drawables.ready()
    }

    /// The drawable of the next frame, of `size` px.
    pub(super) fn drawable(&mut self, size: (u32, u32)) -> Result<Drawable, CompositorError> {
        self.layer
            .setPresentsWithTransaction(self.with_transaction(size));
        if size != self.drawable_size {
            self.layer
                .setDrawableSize(CGSize::new(f64::from(size.0), f64::from(size.1)));
            self.drawable_size = size;
        }
        // One that was asked for before a change of the size does not fit.
        for _ in 0..3 {
            let drawable = self.drawables.next()?;
            let texture = drawable.texture();
            if (texture.width(), texture.height()) == (size.0 as usize, size.1 as usize) {
                return Ok(drawable);
            }
        }
        Err(CompositorError::Busy)
    }

    /// Commits `commands`, which draw to `drawable`, and shows it.
    pub(super) fn show(&mut self, commands: &Commands, drawable: &Drawable, size: (u32, u32)) {
        if !self.with_transaction(size) {
            commands.presentDrawable(ProtocolObject::from_ref(&**drawable));
            commands.commit();
            self.drawables.ask();
            return;
        }
        // The frame and the new size of the layer are one change of the screen.
        commands.commit();
        commands.waitUntilScheduled();
        let scale = self.scale();
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        self.layer.setContentsScale(scale);
        self.layer.setBounds(CGRect::new(
            CGPoint::new(0.0, 0.0),
            CGSize::new(f64::from(size.0) / scale, f64::from(size.1) / scale),
        ));
        drawable.present();
        CATransaction::commit();
        self.shown = Some((size, scale));
        self.drawables.ask();
    }

    /// True if the frame must appear together with changes of layers.
    fn with_transaction(&self, size: (u32, u32)) -> bool {
        self.shown != Some((size, self.scale()))
    }

    fn scale(&self) -> f64 {
        self.root.contentsScale().max(1.0)
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        self.layer.removeFromSuperlayer();
        CATransaction::commit();
    }
}

fn new_layer(device: &Device) -> Retained<CAMetalLayer> {
    let layer = CAMetalLayer::new();
    layer.setDevice(Some(device));
    layer.setPixelFormat(TARGET_FORMAT);
    // Backdrops read the frame so far.
    layer.setFramebufferOnly(false);
    layer.setMaximumDrawableCount(3);
    layer.setDisplaySyncEnabled(true);
    layer.setAllowsNextDrawableTimeout(true);
    // SAFETY: a constant of the framework.
    let name = unsafe { kCGColorSpaceSRGB };
    layer.setColorspace(CGColorSpace::with_name(Some(name)).as_deref());
    layer.setAnchorPoint(CGPoint::new(0.0, 0.0));
    layer.setOpaque(true);
    // SAFETY: a constant of the framework.
    layer.setContentsGravity(unsafe { kCAGravityTopLeft });
    layer
}

/// The thread that waits for drawables.
struct Drawables {
    /// One message asks for one drawable. `None` only while this is dropped.
    requests: Option<Sender<()>>,
    ready: Receiver<Option<Sent<Drawable>>>,
    /// A drawable was asked for and has not come yet.
    waiting: bool,
    /// The drawable of the next frame.
    held: Option<Drawable>,
    /// The last frame waited for the drawable that is on its way, in vain.
    in_vain: bool,
    thread: Option<JoinHandle<()>>,
}

impl Drawables {
    /// `wake` runs on the thread when a drawable has come.
    fn new(
        layer: Retained<CAMetalLayer>,
        wake: Box<dyn Fn() + Send>,
    ) -> Result<Drawables, CompositorError> {
        let (requests, asked) = channel::<()>();
        let (give, ready) = channel();
        let layer = Sent(layer);
        let thread = std::thread::Builder::new()
            .name("swb-drawables".to_owned())
            .spawn(move || {
                let layer = layer.open();
                for () in asked {
                    let drawable = autoreleasepool(|_| layer.nextDrawable());
                    if drawable.is_none() {
                        std::thread::sleep(REST);
                    }
                    if give.send(drawable.map(Sent)).is_err() {
                        break;
                    }
                    wake();
                }
            })
            .map_err(|e| CompositorError::Failed(e.to_string()))?;
        Ok(Drawables {
            requests: Some(requests),
            ready,
            waiting: false,
            held: None,
            in_vain: false,
            thread: Some(thread),
        })
    }

    /// Asks for a drawable if none is there or on its way.
    fn ask(&mut self) {
        if self.held.is_none()
            && !self.waiting
            && let Some(requests) = &self.requests
        {
            self.waiting = requests.send(()).is_ok();
        }
    }

    /// True if [`Drawables::next`] does not wait.
    fn ready(&mut self) -> bool {
        self.ask();
        if self.waiting {
            match self.ready.try_recv() {
                Ok(drawable) => {
                    self.came(drawable);
                    // The system had none: the wake for this one has run, so
                    // another one must follow.
                    self.ask();
                }
                Err(TryRecvError::Empty) => return false,
                // `next` gives the error.
                Err(TryRecvError::Disconnected) => return true,
            }
        }
        self.held.is_some()
    }

    fn came(&mut self, drawable: Option<Sent<Drawable>>) {
        self.waiting = false;
        self.in_vain = false;
        self.held = drawable.map(Sent::open);
    }

    fn next(&mut self) -> Result<Drawable, CompositorError> {
        self.ask();
        if self.waiting {
            let patience = if self.in_vain { NO_PATIENCE } else { PATIENCE };
            match self.ready.recv_timeout(patience) {
                Ok(drawable) => self.came(drawable),
                Err(RecvTimeoutError::Timeout) => self.in_vain = true,
                Err(RecvTimeoutError::Disconnected) => self.waiting = false,
            }
        }
        match self.held.take() {
            Some(drawable) => Ok(drawable),
            None if self.waiting => Err(CompositorError::Busy),
            None if self.thread.as_ref().is_some_and(JoinHandle::is_finished) => Err(
                CompositorError::Failed("the thread for drawables ended".to_owned()),
            ),
            // The system had none within its time.
            None => Err(CompositorError::Busy),
        }
    }
}

impl Drop for Drawables {
    fn drop(&mut self) {
        // The thread ends when the requests end.
        self.requests = None;
        if let Some(thread) = self.thread.take()
            && !self.waiting
            && thread.join().is_err()
        {
            log::warn!("compositor: the thread for drawables panicked");
        }
        // One that waits for the window server ends within a second, alone.
    }
}
