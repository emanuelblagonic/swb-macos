//! The windowed browser: a winit window, a softbuffer surface, the toolbar
//! and one page.

mod clipboard;
mod compose;
mod framelog;
mod ime;
mod input_batch;
mod lock;
mod pointer;
mod toolbar;

use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use swb_automation::Automation;
use swb_engine::{ClockMode, Cursor, Modifiers, Page, PageClock, PageConfig, Pixmap, Size, Url};
use swb_net::Fetcher;
use swb_text::FontContext;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{
    DeviceEvent, DeviceId, ElementState, KeyEvent, MouseScrollDelta, StartCause, WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, KeyLocation, ModifiersState, NamedKey};
use winit::platform::wayland::ActiveEventLoopExtWayland;
use winit::window::{CursorGrabMode, CursorIcon, Window, WindowId};

use crate::url_input::parse_address;
use compose::{Composer, ToolbarKey, compose_window, device_size};
use framelog::FrameLog;
use input_batch::{Input, InputBatch};
use lock::{EscapeTarget, escape_target};
use toolbar::{Notice, Toolbar};

/// Pixels scrolled per wheel "line".
const LINE_SCROLL: f32 = 48.0;

/// The longest time between the clicks of a double or triple click.
const MULTI_CLICK_TIME: Duration = Duration::from_millis(500);

/// The largest distance (in CSS px) between the clicks of a double click.
const MULTI_CLICK_DISTANCE: f32 = 4.0;

/// How long the window shows "Press Esc to exit full screen" after a
/// document enters fullscreen.
const FULLSCREEN_NOTICE: Duration = Duration::from_secs(4);

/// How long the window shows "Press Esc to show your cursor" after the
/// pointer lock starts.
const POINTER_LOCK_NOTICE: Duration = Duration::from_secs(4);

/// The window size (CSS px) that the page uses before the window exists.
const SIZE_WITHOUT_WINDOW: Size = Size::new(1024.0, 768.0);

/// The least time between two wake-ups of the event loop that changed
/// nothing (ADR 0047 notes of feature 7b): a due time that the page cannot
/// consume (a frame that waits for the video thread) does not make the loop
/// run again at once.
const MIN_IDLE_WAKE: Duration = Duration::from_millis(2);

/// The earlier of two optional due times (`None` is no due time).
fn earliest(a: Option<Instant>, b: Option<Instant>) -> Option<Instant> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// When the event loop wakes up next: at `deadline` (the earliest due time
/// of the page and of the automation server, if any). A wake-up that
/// changed nothing (`progressed` false: no task ran and no frame was
/// requested) does not come sooner than [`MIN_IDLE_WAKE`] after `now`, so
/// that a due time in the past does not make the loop spin. The price: a
/// frame that is due within 2 ms after a wake-up that changed nothing waits
/// up to 2 ms (a notify of the video thread that arrives just before a
/// frame time; a painted video then draws up to 2 ms late).
fn wake_deadline(deadline: Option<Instant>, now: Instant, progressed: bool) -> Option<Instant> {
    deadline.map(|d| {
        if progressed {
            d
        } else {
            d.max(now + MIN_IDLE_WAKE)
        }
    })
}

/// True if the window shows nothing: its size is zero (minimized on some
/// platforms), the platform said it is fully covered (`WindowEvent::Occluded`:
/// winit sends it on X11 from the visibility events, and on macOS and
/// iOS; not on Wayland and Windows), or the window manager says it is
/// minimized (`Window::is_minimized`: X11 reads `_NET_WM_STATE_HIDDEN`,
/// Windows and macOS know it, Wayland always gives `None`). On Wayland a
/// hidden surface gets no frame callbacks, so no frame is drawn
/// (ADR 0040 section 3), but the page cannot tell and keeps converting
/// frames.
fn window_hidden(size: (u32, u32), occluded: bool, minimized: Option<bool>) -> bool {
    size.0 == 0 || size.1 == 0 || occluded || minimized == Some(true)
}

/// Events sent to the event loop from other threads.
#[derive(Debug, Clone, Copy)]
enum UserEvent {
    /// A network request completed.
    Network,
    /// An automation request arrived.
    Automation,
}

/// Runs the GUI until the window is closed. With `remote_port`, also runs
/// the automation server.
pub(crate) fn run(
    fetcher: Arc<dyn Fetcher>,
    fonts: FontContext,
    start_url: Option<Url>,
    remote_port: Option<u16>,
    (javascript, animations): (bool, bool),
    now: Option<f64>,
    audio_output: bool,
) -> Result<()> {
    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .build()
        .context("cannot create the event loop (is a display available?)")?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let proxy = event_loop.create_proxy();
    let automation = match remote_port {
        Some(port) => {
            let proxy = proxy.clone();
            let wake = Arc::new(move || {
                // The event loop may already be gone at shutdown.
                let _ = proxy.send_event(UserEvent::Automation);
            });
            let automation = Automation::start(port, wake)
                .with_context(|| format!("cannot start the automation server on port {port}"))?;
            crate::print_server_address(automation.port())?;
            Some(automation)
        }
        None => None,
    };
    let mut app = App::new(fetcher, fonts, start_url, proxy, javascript);
    app.page.set_clock(PageClock::new(ClockMode::Real, now));
    app.page.set_animations(animations);
    app.audio_output(audio_output);
    app.automation = automation;
    event_loop.run_app(&mut app).context("event loop failed")?;
    Ok(())
}

struct Gfx {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
}

struct App {
    page: Page,
    start_url: Option<Url>,
    gfx: Option<Gfx>,
    toolbar: Toolbar,
    modifiers: ModifiersState,
    cursor: PhysicalPosition<f64>,
    /// True while the left button is held after a press in the address
    /// field (drag selection).
    selecting: bool,
    /// The last press of the left button in the page: time, position (CSS
    /// px) and click count, to detect double and triple clicks.
    last_press: Option<(Instant, (f32, f32), u32)>,
    /// True while the left button is held after a press in the page.
    page_pressed: bool,
    /// True while the middle or the secondary button is held after a press
    /// in the page (the page gets the pointer events of these buttons and
    /// nothing else: swb has no context menu and no autoscroll or paste).
    page_aux_pressed: [bool; 2],
    /// The pointer is over the window (a move since the last `CursorLeft`).
    pointer_inside: bool,
    /// The system clipboard, shared with the page's.
    clipboard: clipboard::SharedClipboard,
    automation: Option<Automation>,
    /// The pointer move and the wheel delta that the current batch of
    /// window events left for its end (ADR 0040 section 1).
    batch: InputBatch,
    /// What the last frame showed besides the page; `None` before the first
    /// frame. A frame is drawn when it differs from the state now, or when
    /// the page's frame is outdated (ADR 0040 section 2).
    drawn: Option<FrameKey>,
    /// True after a frame failed (the surface or the buffer): no frame is
    /// requested until the window changes or the user's next input, so a
    /// lasting failure does not loop and a passing one does not leave the
    /// window stale.
    frame_failed: bool,
    /// The page title that the window title shows (`None`: not set yet).
    shown_title: Option<String>,
    /// The mouse cursor that the window shows (ADR 0040 section 4).
    shown_cursor: ShownCursor,
    /// The input of the current batch of window events, for the frame log.
    frame_log: FrameLog,
    /// The kept pixmaps of the frame (`None` before the first frame).
    composer: Option<Composer>,
    /// The text that an input method composes in the page (`ime.rs`).
    composition: ime::Composition,
    /// The window allows input methods (`Window::set_ime_allowed`).
    ime_allowed: bool,
    /// The area of the caret that the window last told the input method, in
    /// device pixels.
    caret_area: Option<swb_layout::Rect>,
    /// The window size in device pixels at the last `Resized` event.
    window_pixels: (u32, u32),
    /// The last `WindowEvent::Occluded` (the window is fully covered).
    occluded: bool,
    /// `Window::is_minimized` as of the last event that can change it.
    minimized: Option<bool>,
    /// The window shows a fullscreen document: no toolbar, a borderless
    /// fullscreen window ([`App::sync_fullscreen`]).
    fullscreen_shown: bool,
    /// The window was seen fullscreen since `fullscreen_shown` became true.
    window_was_fullscreen: bool,
    /// The press of Escape that left fullscreen went to the browser: its
    /// repeats and its release do too.
    swallow_escape_release: bool,
    /// The window has the keyboard focus (winit `Focused`).
    window_focused: bool,
    /// What the page was last told about the window's focus
    /// ([`App::sync_page_focus`]).
    page_focus_sent: bool,
    /// Until when the window shows the notice "Press Esc to exit full
    /// screen" (after each entry into fullscreen, [`FULLSCREEN_NOTICE`]).
    notice_until: Option<Instant>,
    /// The cursor grab that the window holds for the page's pointer lock
    /// (M23 step 7b, [`lock`]); `None` without a lock.
    grab: Option<CursorGrabMode>,
    /// Until when the window shows "Press Esc to show your cursor" (after the
    /// grab starts, [`POINTER_LOCK_NOTICE`]).
    lock_notice_until: Option<Instant>,
    /// The raw mouse motion is in CSS px already (Wayland), else in device
    /// pixels ([`lock::motion_css`]).
    motion_is_logical: bool,
}

/// What a frame shows besides the page (see [`App::frame_wanted`]).
#[derive(Clone, Debug, PartialEq)]
struct FrameKey {
    /// The window size in device pixels.
    size: (u32, u32),
    scale: f32,
    /// The inputs of the toolbar.
    toolbar: ToolbarKey,
    /// The hovered link (the status bubble).
    status: Option<String>,
    /// The notice that shows.
    notice: Option<Notice>,
}

/// The mouse cursor that the window shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ShownCursor {
    /// Not set yet (a new window).
    Unset,
    /// Hidden (`cursor: none`).
    Hidden,
    /// The icon.
    Icon(CursorIcon),
}

impl ShownCursor {
    fn of(icon: Option<CursorIcon>) -> ShownCursor {
        icon.map_or(ShownCursor::Hidden, ShownCursor::Icon)
    }

    fn is_visible(self) -> bool {
        matches!(self, ShownCursor::Icon(_))
    }
}

/// The settings of the page of a window (not of a headless run).
fn configure_window_page(page: &mut Page) {
    // The window paints frames: running animations get a rendering
    // update at each frame (ADR 0044 section 8).
    page.set_paints_frames(true);
    // The wheel and the keys scroll over some frames, as in Chromium's
    // windows (ADR 0077).
    page.set_smooth_user_scroll(true);
    // A request for the pointer lock waits for the window's answer: it
    // grabs the cursor (M23 step 7b, [`lock`]).
    page.set_pointer_lock_host(swb_engine::PointerLockHost::Ask);
    // Scrollbars take no space; overlay indicators show what scrolls.
    page.set_scroll_indicators(true);
}

impl App {
    fn new(
        fetcher: Arc<dyn Fetcher>,
        fonts: FontContext,
        start_url: Option<Url>,
        proxy: EventLoopProxy<UserEvent>,
        javascript: bool,
    ) -> Self {
        let notify = Arc::new(move || {
            // The event loop may already be gone at shutdown.
            let _ = proxy.send_event(UserEvent::Network);
        });
        // The page runs on the main thread: its stack limit must be enough
        // for JavaScript (ADR 0028 section 2). Without it, the page keeps
        // JavaScript off whatever sets it.
        let scripts_allowed = crate::stack::main_stack_is_enough();
        if !scripts_allowed {
            log::warn!(
                "the stack limit of the process is below {} MiB: JavaScript stays off (see `ulimit -s`)",
                crate::stack::MIN_MAIN_STACK / (1024 * 1024)
            );
        }
        let config = PageConfig {
            fetcher,
            notify,
            network_threads: PageConfig::DEFAULT_NETWORK_THREADS,
            scripts_allowed,
        };
        let mut page = Page::new(config, fonts, SIZE_WITHOUT_WINDOW, 1.0);
        crate::webgl::give_host(&mut page);
        page.set_javascript(javascript && scripts_allowed);
        configure_window_page(&mut page);
        let clipboard = clipboard::SharedClipboard::default();
        page.set_clipboard(Box::new(clipboard::SystemClipboardHandle(
            clipboard.clone(),
        )));
        App {
            page,
            start_url,
            gfx: None,
            toolbar: Toolbar::default(),
            modifiers: ModifiersState::empty(),
            cursor: PhysicalPosition::new(0.0, 0.0),
            selecting: false,
            last_press: None,
            page_pressed: false,
            page_aux_pressed: [false; 2],
            pointer_inside: false,
            clipboard,
            automation: None,
            batch: InputBatch::default(),
            drawn: None,
            frame_failed: false,
            shown_title: None,
            shown_cursor: ShownCursor::Unset,
            frame_log: FrameLog::new(),
            composer: None,
            composition: ime::Composition::None,
            ime_allowed: false,
            caret_area: None,
            window_pixels: (1, 1),
            occluded: false,
            minimized: None,
            fullscreen_shown: false,
            window_was_fullscreen: false,
            swallow_escape_release: false,
            window_focused: true,
            page_focus_sent: true,
            notice_until: None,
            grab: None,
            lock_notice_until: None,
            motion_is_logical: false,
        }
    }

    /// Turns the audio output on (M14 feature 8, ADR 0047 section 8): the
    /// media elements that play with audio join the PipeWire mixer. The
    /// device opens when an element first plays with audio; no server or no
    /// device leaves the elements on the silent output. Without the feature
    /// `media` there is nothing to play.
    #[cfg_attr(not(feature = "media"), allow(clippy::unused_self))]
    fn audio_output(&mut self, on: bool) {
        #[cfg(feature = "media")]
        if on {
            self.page
                .set_audio_output(Some(swb_media::output::Output::pipewire()));
        }
        #[cfg(not(feature = "media"))]
        let _ = on;
    }

    /// Tells the page whether the window is hidden, so that the videos
    /// convert no frames (ADR 0047 notes of feature 7b).
    fn sync_window_hidden(&mut self) {
        if self.gfx.is_none() {
            return;
        }
        // The size comes from the last `Resized` event: reading it from the
        // window costs a request to the X server at each wake-up.
        let hidden = window_hidden(self.window_pixels, self.occluded, self.minimized);
        self.page.set_window_hidden(hidden);
    }

    /// Reads the window manager's idea of the minimized state, after an
    /// event that can change it (it costs a property read on X11, also at
    /// each `Resized` of an interactive resize: dozens a second;
    /// kept because a window manager need not send `Occluded` or
    /// `Focused` when it minimizes, and untested on a real one).
    fn read_minimized(&mut self) {
        self.minimized = self.gfx.as_ref().and_then(|g| g.window.is_minimized());
    }

    /// A wheel event without Ctrl: the delta in CSS px of the page, noted
    /// for the end of the batch (`apply_wheel`). A line is `LINE_SCROLL` px
    /// at the desktop scale (divided by the zoom Z); a pixel delta is in
    /// device px (divided by the page scale S; ADR 0063 section 6).
    fn scroll_wheel(&mut self, delta: MouseScrollDelta) {
        let zoom = self.page.shown_zoom() as f32;
        let (dx, dy) = match delta {
            MouseScrollDelta::LineDelta(x, y) => (-x * LINE_SCROLL / zoom, -y * LINE_SCROLL / zoom),
            MouseScrollDelta::PixelDelta(p) => {
                let scale = f64::from(self.page_scale());
                (-(p.x / scale) as f32, -(p.y / scale) as f32)
            }
        };
        self.batch.add_wheel(dx, dy);
    }

    /// Ctrl + wheel: the page gets the `wheel` event, then the zoom steps
    /// (`Page::zoom_wheel`, ADR 0063 section 2): one step per notch (line
    /// delta; up zooms in), pixel deltas add up per 120 desktop px. Over the
    /// toolbar nothing happens (a locked pointer's wheel goes to the page).
    fn zoom_wheel(&mut self, delta: MouseScrollDelta) {
        // The page's pointer state first: the event is at the pointer.
        self.flush_move();
        let wheel_units = match delta {
            MouseScrollDelta::LineDelta(_, y) => -y * swb_engine::WHEEL_NOTCH,
            MouseScrollDelta::PixelDelta(p) => -(p.y / f64::from(self.scale())) as f32,
        };
        let (x, y) = self.page_point(self.cursor);
        if y >= 0.0 || self.pointer_grabbed() {
            self.page.zoom_wheel(x, y.max(0.0), wheel_units);
        }
    }

    /// Scrolls by the whole pixels of the wheel delta collected since the
    /// last batch of events: over the page, the innermost scroll container
    /// under the pointer that can scroll in that direction, else the page;
    /// over the toolbar, the page.
    fn apply_wheel(&mut self) {
        let (whole_x, whole_y) = self.batch.take_wheel();
        if whole_x == 0.0 && whole_y == 0.0 {
            return;
        }
        let (x, y) = self.page_point(self.cursor);
        if y >= 0.0 || self.pointer_grabbed() {
            // A locked pointer's wheel goes to the locked element, wherever
            // a confined cursor is.
            self.page.wheel(x, y.max(0.0), whole_x, whole_y);
        } else {
            self.page.wheel_page(whole_x, whole_y);
        }
    }

    /// Notes an input event and applies the pointer move that it must see
    /// (ADR 0040 section 1).
    fn before_input(&mut self, input: Input) {
        // The user's input tries a failed frame again.
        self.frame_failed = false;
        if let Some(position) = self.batch.push(input) {
            self.apply_move(position);
        }
        // A relative motion before a press, a key or a wheel turn reaches the
        // page before it (the order of the user's input).
        if !matches!(input, Input::Move(_)) {
            self.apply_motion();
        }
    }

    /// Applies the pending pointer move, for work that reads the page's
    /// pointer state.
    fn flush_move(&mut self) {
        if let Some(position) = self.batch.take_move() {
            self.apply_move(position);
        }
        self.apply_motion();
    }

    /// The state of the window that a frame shows, besides the page: the
    /// toolbar, the status bubble, the window size and the scale.
    fn frame_key(&self) -> Option<FrameKey> {
        let gfx = self.gfx.as_ref()?;
        let size = gfx.window.inner_size();
        Some(FrameKey {
            size: (size.width, size.height),
            scale: self.scale(),
            toolbar: ToolbarKey::of(&self.page, &self.toolbar),
            status: self.page.hovered_link().map(|u| u.as_str().to_owned()),
            notice: self.notice(),
        })
    }

    /// The notice that the window shows: that Escape shows the cursor (the
    /// first [`POINTER_LOCK_NOTICE`] after each lock), else that Escape
    /// leaves fullscreen (the first [`FULLSCREEN_NOTICE`] after each entry,
    /// and when a lock notice overlaps it, the full time after that notice).
    /// The browser draws it over the page, so a page cannot cover or move it.
    fn notice(&self) -> Option<Notice> {
        let lock = self
            .pointer_grabbed()
            .then_some(self.lock_notice_until)
            .flatten();
        let fullscreen = self.fullscreen_shown.then_some(self.notice_until).flatten();
        notice_at(Instant::now(), lock, fullscreen)
    }

    /// When the notice that shows now ends.
    fn notice_deadline(&self) -> Option<Instant> {
        let lock = self
            .pointer_grabbed()
            .then_some(self.lock_notice_until)
            .flatten();
        let fullscreen = self.fullscreen_shown.then_some(self.notice_until).flatten();
        match notice_at(Instant::now(), lock, fullscreen)? {
            Notice::PointerLock => lock,
            Notice::Fullscreen => fullscreen.map(|until| fullscreen_notice_end(until, lock)),
        }
    }

    /// True if a frame would differ from the last one: the page's frame is
    /// outdated, or the toolbar or the window changed (ADR 0040 section 2).
    /// A window without pixels (minimized) shows nothing.
    fn frame_wanted(&self) -> bool {
        if self.frame_failed {
            return false;
        }
        let Some(key) = self.frame_key() else {
            return false;
        };
        if key.size.0 == 0 || key.size.1 == 0 {
            return false;
        }
        self.drawn.as_ref() != Some(&key) || self.page.frame_outdated()
    }

    /// The modifiers in the engine's form.
    fn engine_modifiers(&self) -> Modifiers {
        Modifiers {
            shift: self.modifiers.shift_key(),
            ctrl: self.modifiers.control_key(),
            alt: self.modifiers.alt_key(),
            meta: self.modifiers.super_key(),
        }
    }

    /// The modifiers for the event of a key that goes down (`pressed`) or up:
    /// those of the window, with the flag of the key itself set after its
    /// press and cleared after its release when it is a modifier key. winit
    /// can report the change of the modifiers before or after the key, so the
    /// key's own flag does not rely on the order (Chromium: `shiftKey` is true
    /// on the `keydown` of Shift and false on its `keyup`).
    fn key_modifiers(&self, key: &swb_engine::Key, pressed: bool) -> Modifiers {
        use swb_engine::Key as K;
        let mut modifiers = self.engine_modifiers();
        match key {
            K::Shift(_) => modifiers.shift = pressed,
            K::Control(_) => modifiers.ctrl = pressed,
            K::Alt(_) => modifiers.alt = pressed,
            K::Meta(_) => modifiers.meta = pressed,
            _ => {}
        }
        modifiers
    }

    /// Puts text on the clipboard (or, on Linux, the primary selection,
    /// which a middle click pastes).
    fn copy(&mut self, text: String, primary: bool) {
        if text.is_empty() {
            return;
        }
        let result = self.clipboard.with(|clipboard| {
            if primary {
                set_primary(clipboard, text)
            } else {
                clipboard.set_text(text)
            }
        });
        if let Some(Err(e)) = result {
            log::warn!("cannot copy to the clipboard: {e}");
        }
    }

    /// The text on the clipboard.
    fn paste(&mut self) -> Option<String> {
        self.clipboard.with(|c| c.get_text().ok()).flatten()
    }

    /// The click count of a press at (x, y): 2 or 3 if it follows earlier
    /// presses closely, otherwise 1. A page click passes toolbar-space
    /// coordinates (device px / D), so that the distance of a multi-click
    /// does not scale with the zoom.
    fn click_count(&mut self, x: f32, y: f32) -> u32 {
        let now = Instant::now();
        let count = match self.last_press {
            Some((time, (px, py), count))
                if now.duration_since(time) <= MULTI_CLICK_TIME
                    && (x - px).hypot(y - py) <= MULTI_CLICK_DISTANCE =>
            {
                count % 3 + 1
            }
            _ => 1,
        };
        self.last_press = Some((now, (x, y), count));
        count
    }

    fn scale(&self) -> f32 {
        self.gfx
            .as_ref()
            .map_or(1.0, |g| g.window.scale_factor() as f32)
    }

    /// Window size in CSS px.
    fn window_size(&self) -> Size {
        let Some(gfx) = &self.gfx else {
            return SIZE_WITHOUT_WINDOW;
        };
        let s = gfx.window.inner_size();
        let scale = self.scale();
        Size::new(s.width as f32 / scale, s.height as f32 / scale)
    }

    /// The CSS viewport of the page at zoom 1 (ADR 0063 section 1):
    /// the window below the toolbar in device px times `1 / D` in `f32`
    /// (not divided by D: Chromium's rule, and the product of the zoom's
    /// own `1 / Z` goes on from it). The page applies the zoom itself.
    fn update_viewport(&mut self) {
        let Some(gfx) = &self.gfx else {
            return;
        };
        let scale = self.scale();
        let pixels = gfx.window.inner_size();
        let (width, height) = (pixels.width, pixels.height);
        let inverse = 1.0 / scale;
        let area = (height as f32 - self.toolbar_rows()).max(1.0);
        self.page.set_viewport(
            Size::new((width as f32 * inverse).max(1.0), (area * inverse).max(1.0)),
            scale,
        );
    }

    /// The page scale S: the desktop scale D times the zoom Z, in `f32` as
    /// the page has it (ADR 0063 section 1). The toolbar and the status
    /// bubble stay at D.
    fn page_scale(&self) -> f32 {
        self.scale() * self.page.shown_zoom() as f32
    }

    /// The rows of the toolbar in device px (the composer's): none while
    /// the window shows a fullscreen document.
    fn toolbar_rows(&self) -> f32 {
        if self.fullscreen_shown {
            0.0
        } else {
            compose::toolbar_rows(self.scale()) as f32
        }
    }

    /// A window position (device px) in CSS px of the page area at the
    /// page scale S, below the toolbar (ADR 0063 section 6): `(p - rows) /
    /// S`. `y` is negative over the toolbar.
    fn page_point(&self, position: PhysicalPosition<f64>) -> (f32, f32) {
        window_to_page(position, self.toolbar_rows(), self.page_scale())
    }

    /// A window position (device px) in CSS px of the toolbar, at the
    /// desktop scale D.
    fn toolbar_point(&self, position: PhysicalPosition<f64>) -> (f32, f32) {
        let scale = self.scale();
        (position.x as f32 / scale, position.y as f32 / scale)
    }

    /// True if the window row `y` (device px) is in the toolbar.
    fn in_toolbar(&self, y: f64) -> bool {
        (y as f32) < self.toolbar_rows()
    }

    /// Makes the window follow the page's fullscreen state (ADR 0048
    /// section 10, "The GUI"): an element of the page entering fullscreen
    /// hides the toolbar and makes the window borderless fullscreen;
    /// leaving restores both. The viewport changes with the window (the page
    /// gets `resize`). A window that the desktop takes out of fullscreen
    /// takes the page out too, once it was seen fullscreen (a window manager
    /// answers the request later, and a display without one never does).
    fn sync_fullscreen(&mut self) {
        let wanted = self.page.is_fullscreen();
        if wanted != self.fullscreen_shown {
            let Some(gfx) = &self.gfx else {
                return;
            };
            self.fullscreen_shown = wanted;
            self.window_was_fullscreen = false;
            self.notice_until = wanted.then(|| Instant::now() + FULLSCREEN_NOTICE);
            gfx.window
                .set_fullscreen(wanted.then_some(winit::window::Fullscreen::Borderless(None)));
            if wanted {
                self.toolbar.focused = false;
                self.selecting = false;
            }
            self.flush_move();
            self.update_viewport();
            self.drawn = None;
            return;
        }
        if !wanted {
            return;
        }
        let Some(gfx) = &self.gfx else {
            return;
        };
        if gfx.window.fullscreen().is_some() {
            self.window_was_fullscreen = true;
        } else if self.window_was_fullscreen {
            log::debug!("the window left fullscreen: the page leaves it too");
            self.page.exit_fullscreen_fully();
        }
    }

    fn request_redraw(&self) {
        if let Some(gfx) = &self.gfx {
            gfx.window.request_redraw();
        }
    }

    fn sync_address(&mut self) {
        if !self.toolbar.focused {
            let text = self.page.url().map_or("", Url::as_str).to_owned();
            if text != self.toolbar.address.text() {
                self.toolbar.address.set_text(&text);
            }
        }
        // The window title only when the page title changed (ADR 0040
        // section 4): on Wayland a new title draws the decorations again.
        let page_title = self.page.title();
        if let Some(gfx) = &self.gfx
            && self.shown_title.as_deref() != Some(page_title)
        {
            let title = match page_title {
                "" => "swb".to_owned(),
                t => format!("{t} — swb"),
            };
            gfx.window.set_title(&title);
            self.shown_title = Some(page_title.to_owned());
        }
    }

    fn navigate_to_input(&mut self) {
        match parse_address(self.toolbar.address.text()) {
            Ok(url) => {
                self.toolbar.focused = false;
                self.page.navigate(url);
            }
            Err(e) => log::warn!("invalid address: {e}"),
        }
        self.sync_address();
    }

    fn redraw(&mut self) -> Result<()> {
        let started = Instant::now();
        let scale = self.scale();
        let Some(gfx) = &mut self.gfx else {
            return Ok(());
        };
        let phys = gfx.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(phys.width), NonZeroU32::new(phys.height)) else {
            return Ok(());
        };
        gfx.surface
            .resize(w, h)
            .map_err(|e| anyhow::anyhow!("resize failed: {e}"))?;

        // The layers stay between frames; a new window size or scale makes
        // new ones (ADR 0040 section 5).
        let size = (w.get(), h.get());
        let toolbar = !self.fullscreen_shown;
        let notice = self.notice();
        if !self
            .composer
            .as_ref()
            .is_some_and(|c| c.fits(size, scale) && c.has_toolbar() == toolbar)
        {
            self.composer = None;
            self.composer = Some(Composer::with_toolbar(size, scale, toolbar)?);
        }
        let Some(composer) = &mut self.composer else {
            return Ok(());
        };
        composer.set_notice(notice);
        let rendered = composer.compose(&mut self.page, &self.toolbar);

        let Some(gfx) = &mut self.gfx else {
            return Ok(());
        };
        let mut buffer = gfx
            .surface
            .buffer_mut()
            .map_err(|e| anyhow::anyhow!("buffer failed: {e}"))?;
        // A buffer that holds the last frame (age 1) gets only the rows that
        // changed; any other gets every pixel.
        let changed = composer.take_changed_rows().filter(|_| buffer.age() == 1);
        composer.write_buffer(&mut buffer, changed.as_deref());
        let composed = Instant::now();
        // The compositor's frame callback paces the next frame (ADR 0040
        // section 3).
        gfx.window.pre_present_notify();
        let presented = match changed {
            Some(rows) => buffer.present_with_damage(&damage_rects(&rows, w)),
            None => buffer.present(),
        };
        presented.map_err(|e| anyhow::anyhow!("present failed: {e}"))?;
        self.frame_log
            .frame(started, rendered, composed, composer.damage.as_ref());
        let page = &self.page;
        self.frame_log.sync(|| page.media_sync_samples());
        self.drawn = self.frame_key();
        Ok(())
    }

    /// Executes automation requests. Returns true if one was executed.
    fn process_automation(&mut self, event_loop: &ActiveEventLoop) -> bool {
        if self.automation.is_none() {
            return false;
        }
        // A request reads the page's pointer state.
        self.flush_move();
        let Some(automation) = &mut self.automation else {
            return false;
        };
        let executed = automation.process(&mut self.page);
        if automation.close_requested() {
            automation.finish_close();
            event_loop.exit();
        }
        executed
    }

    /// Tells the page when it loses or gets the keyboard focus: the window
    /// loses it, or the address bar takes it. The page then gets `blur` and
    /// `focus` and `document.hasFocus()` follows. Only a change is sent, so a
    /// page that gave the focus up itself (Tab) keeps it that way.
    fn sync_page_focus(&mut self) {
        let focused = self.window_focused && !self.toolbar.focused;
        if focused != self.page_focus_sent {
            self.page_focus_sent = focused;
            self.page.set_window_focus(focused);
        }
    }

    fn handle_key(&mut self, event_loop: &ActiveEventLoop, event: &KeyEvent) {
        if event.state != ElementState::Pressed {
            if matches!(event.logical_key, Key::Named(NamedKey::Escape))
                && std::mem::take(&mut self.swallow_escape_release)
            {
                return;
            }
            // The page sees the release of a key (`keyup`).
            if !self.toolbar.focused
                && let Some(key) = engine_key_of(event)
            {
                let modifiers = self.key_modifiers(&key, false);
                self.page.key_up(&key, modifiers);
            }
            return;
        }
        // The repeats of the Escape that left fullscreen belong to the
        // browser too, like its release.
        if event.repeat
            && matches!(event.logical_key, Key::Named(NamedKey::Escape))
            && self.swallow_escape_release
        {
            return;
        }
        let ctrl = self.modifiers.control_key();
        let alt = self.modifiers.alt_key();

        let zoom = self.zoom_key_of(event);

        // Global shortcuts.
        match &event.logical_key {
            // Escape leaves fullscreen and is not given to the page (ADR
            // 0048 section 10; Fullscreen "fully exit fullscreen").
            Key::Named(NamedKey::Escape)
                if escape_target(
                    self.lock_held(),
                    self.fullscreen_shown || self.page.is_fullscreen(),
                ) == EscapeTarget::PointerLock =>
            {
                self.end_lock_by_escape();
                self.swallow_escape_release = true;
            }
            Key::Named(NamedKey::Escape) if self.fullscreen_shown || self.page.is_fullscreen() => {
                self.page.exit_fullscreen_fully();
                self.swallow_escape_release = true;
                self.sync_fullscreen();
            }
            Key::Character(c)
                if ctrl && (c.eq_ignore_ascii_case("q") || c.eq_ignore_ascii_case("w")) =>
            {
                event_loop.exit();
            }
            // The address field has no toolbar to show in fullscreen: the
            // key goes to the page like any other.
            Key::Character(c)
                if ctrl
                    && c.eq_ignore_ascii_case("l")
                    && !self.fullscreen_shown
                    && !self.pointer_grabbed() =>
            {
                self.toolbar.focused = true;
                self.toolbar.address.select_all();
            }
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("r") => {
                self.reload_key(event);
            }
            // Ctrl+Shift+J: the JavaScript toggle.
            Key::Character(c)
                if ctrl && self.modifiers.shift_key() && c.eq_ignore_ascii_case("j") =>
            {
                self.toggle_javascript();
            }
            Key::Named(NamedKey::F5) => self.reload_key(event),
            _ if zoom.is_some() => {
                if let Some((key, step)) = zoom {
                    self.zoom_key(event, &key, step);
                }
            }
            Key::Named(NamedKey::ArrowLeft) if alt => {
                self.page.go_back();
                self.sync_address();
            }
            Key::Named(NamedKey::ArrowRight) if alt => {
                self.page.go_forward();
                self.sync_address();
            }
            _ if self.toolbar.focused => self.handle_address_key(event),
            _ => self.handle_page_key(event),
        }
    }

    /// The key and the zoom step that the key press asks for (ADR 0063
    /// section 2), if it is a zoom key: Ctrl with `=`, `+`, `-` or `0`, or
    /// the keypad's `+`, `-` and (Num Lock on) 0.
    fn zoom_key_of(&self, event: &KeyEvent) -> Option<(swb_engine::Key, swb_engine::ZoomStep)> {
        let key = engine_key_of(event)?;
        let step = swb_engine::zoom_key(&key, self.engine_modifiers())?;
        Some((key, step))
    }

    /// A zoom key. The page gets `keydown` first and zooms only if the page
    /// did not cancel it; a repeat of a held key does not zoom
    /// (`Page::browser_key_down`). While the address field has the focus the
    /// page gets nothing and the key zooms the page (Chromium's zoom keys
    /// work in its address bar; the page's view of it was not measured).
    fn zoom_key(&mut self, event: &KeyEvent, key: &swb_engine::Key, step: swb_engine::ZoomStep) {
        if self.toolbar.focused {
            if !event.repeat {
                self.page.zoom_step(step);
            }
        } else {
            let modifiers = self.key_modifiers(key, true);
            self.page.browser_key_down(key, modifiers, event.repeat);
        }
        self.sync_address();
    }

    /// F5 or Ctrl+R: the page gets `keydown` first and the browser reloads
    /// only if the page did not handle it (Chromium; a script may keep the
    /// page). The address field has the focus: the page sees nothing. A
    /// repeat of the key does not reload again.
    fn reload_key(&mut self, event: &KeyEvent) {
        let handled_by_page = if !self.toolbar.focused
            && let Some(key) = engine_key_of(event)
        {
            let modifiers = self.key_modifiers(&key, true);
            self.page.key_down_repeating(&key, modifiers, event.repeat)
        } else {
            false
        };
        if handled_by_page || event.repeat {
            return;
        }
        self.page.reload();
    }

    /// A key press while the address field has the focus.
    fn handle_address_key(&mut self, event: &KeyEvent) {
        let ctrl = self.modifiers.control_key();
        let shift = self.modifiers.shift_key();
        let field = &mut self.toolbar.address;
        match &event.logical_key {
            Key::Named(NamedKey::Enter) => {
                self.navigate_to_input();
            }
            Key::Named(NamedKey::Escape) => {
                self.toolbar.focused = false;
                self.sync_address();
            }
            Key::Named(NamedKey::Backspace) => {
                field.backspace();
            }
            Key::Named(NamedKey::Delete) => {
                field.delete();
            }
            Key::Named(NamedKey::ArrowLeft) => field.left(shift),
            Key::Named(NamedKey::ArrowRight) => field.right(shift),
            Key::Named(NamedKey::Home) => field.home(shift),
            Key::Named(NamedKey::End) => field.end(shift),
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("a") => field.select_all(),
            Key::Character(c)
                if ctrl && (c.eq_ignore_ascii_case("c") || c.eq_ignore_ascii_case("x")) =>
            {
                let range = field.selection();
                if !range.is_empty() {
                    let text = field.text().get(range).unwrap_or("").to_owned();
                    if c.eq_ignore_ascii_case("x") {
                        field.delete_selection();
                    }
                    self.copy(text, false);
                }
            }
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("v") => {
                if let Some(text) = self.paste() {
                    // The address is one line.
                    let line = text.replace(['\n', '\r'], " ");
                    self.toolbar.address.insert(line.trim());
                }
            }
            _ if !ctrl => {
                // Tab and other control keys produce text too.
                if let Some(text) = event
                    .text
                    .as_deref()
                    .filter(|t| !t.chars().any(char::is_control))
                {
                    field.insert(text);
                }
            }
            _ => {}
        }
    }

    /// A key press while the page has the focus. Typed text goes to the
    /// editable content that has the focus; Backspace outside it goes back
    /// in the history; Escape goes to the page and, if it does not handle
    /// it, stops the load. Every other key, with the clipboard shortcuts
    /// (Ctrl+C, Ctrl+X, Ctrl+V and the others), goes to the page: it
    /// handles the focus navigation, the activation, the scrolling and the
    /// editing keys, and its `copy`, `cut` and `paste` events come first.
    fn handle_page_key(&mut self, event: &KeyEvent) {
        let modifiers = self.engine_modifiers();
        let editing = self.page.has_editable_focus();
        // Ctrl+C, Ctrl+X, Ctrl+V and the other shortcuts of the clipboard go
        // to the page as keys: its `copy`, `cut` and `paste` come first
        // (`swb_engine::Page::set_clipboard`).
        match &event.logical_key {
            // Typed text (also composed characters and Space) without
            // shortcut modifiers.
            _ if editing
                && !modifiers.ctrl
                && !modifiers.alt
                && !modifiers.meta
                && event
                    .text
                    .as_deref()
                    .is_some_and(|t| !t.chars().any(char::is_control)) =>
            {
                if let Some(text) = &event.text {
                    let mut chars = text.chars();
                    let single = chars.next().is_some() && chars.next().is_none();
                    if single && self.page.has_script_runtime() {
                        // One character is a key press for the page's
                        // key events; a composed string is only text.
                        self.page.key_down_repeating(
                            &typed_key(event.location, &event.logical_key, text),
                            modifiers,
                            event.repeat,
                        );
                    } else {
                        self.page.insert_text(text);
                    }
                }
            }
            Key::Named(NamedKey::Backspace) if modifiers.is_empty() && !editing => {
                self.page.go_back();
                self.sync_address();
            }
            // The page gets Escape first (it closes a popover or a dialog, and a
            // script may cancel it); the browser stops the load only when the
            // page did not handle it. (Before M15 step 7a the window kept the
            // key for the stop, so the player's menus did not close.)
            Key::Named(NamedKey::Escape) => {
                if !self
                    .page
                    .key_down_repeating(&swb_engine::Key::Escape, modifiers, event.repeat)
                {
                    self.page.stop();
                }
                self.sync_address();
            }
            _ => {
                if let Some(key) = engine_key_of(event) {
                    let modifiers = self.key_modifiers(&key, true);
                    self.page.key_down_repeating(&key, modifiers, event.repeat);
                    self.sync_address();
                }
            }
        }
    }

    /// Flips the JavaScript setting. It applies to the next document (a
    /// reload). It does nothing if the stack limit rules JavaScript out
    /// (the page refuses it).
    fn toggle_javascript(&mut self) {
        if !self.page.javascript_available() {
            log::warn!("JavaScript is not available: the stack limit of the process is too low");
            return;
        }
        let enabled = !self.page.javascript();
        self.page.set_javascript(enabled);
        log::info!(
            "JavaScript {} for the next document",
            if enabled { "on" } else { "off" }
        );
    }
}

/// A window position in device px as a point of the page area in CSS px at
/// the page scale `scale`: below the `rows` of the toolbar (ADR 0063 section
/// 6). `y` is negative over the toolbar.
fn window_to_page(position: PhysicalPosition<f64>, rows: f32, scale: f32) -> (f32, f32) {
    (
        position.x as f32 / scale,
        (position.y as f32 - rows) / scale,
    )
}

/// The engine's form of the key of a window event: [`engine_key`], and
/// Shift, Control, Alt and Meta alone with their side (`location`). The
/// Windows or "Super" key is Meta, as in the DOM.
fn engine_key_of(event: &KeyEvent) -> Option<swb_engine::Key> {
    use swb_engine::{Key as K, Side};
    if event.location == KeyLocation::Numpad
        && let Some(key) = keypad_key(&event.logical_key)
    {
        return Some(key);
    }
    let side = if event.location == KeyLocation::Right {
        Side::Right
    } else {
        Side::Left
    };
    match &event.logical_key {
        Key::Named(NamedKey::Shift) => Some(K::Shift(side)),
        Key::Named(NamedKey::Control) => Some(K::Control(side)),
        Key::Named(NamedKey::Alt) => Some(K::Alt(side)),
        Key::Named(NamedKey::Meta | NamedKey::Super) => Some(K::Meta(side)),
        key => engine_key(key),
    }
}

/// The key of one typed character for the page's key events: the keypad
/// key for a key of the numeric keypad (`location` 3, `Numpad5`, as for its
/// `keyup`), else the character.
fn typed_key(location: KeyLocation, logical: &Key, text: &str) -> swb_engine::Key {
    if location == KeyLocation::Numpad
        && let Some(key) = keypad_key(logical)
    {
        return key;
    }
    swb_engine::Key::Character(text.to_owned())
}

/// The engine's form of a key of the numeric keypad (`location` Numpad):
/// `Key::Keypad` with the state of Num Lock, which the logical key shows (a
/// digit with Num Lock on, the navigation key that it stands for with it
/// off). `None` for a key that the engine has no keypad form for.
fn keypad_key(key: &Key) -> Option<swb_engine::Key> {
    use swb_engine::{Key as K, KeypadButton as B};
    let (button, num_lock) = match key {
        Key::Character(c) => match c.as_str() {
            "+" => (B::Add, true),
            "-" => (B::Subtract, true),
            "*" => (B::Multiply, true),
            "/" => (B::Divide, true),
            "." | "," => (B::Decimal, true),
            digit if digit.len() == 1 => (B::Digit(digit.parse::<u8>().ok()?), true),
            _ => return None,
        },
        Key::Named(named) => match named {
            NamedKey::Enter => (B::Enter, true),
            NamedKey::Delete => (B::Decimal, false),
            NamedKey::Insert => (B::Digit(0), false),
            NamedKey::End => (B::Digit(1), false),
            NamedKey::ArrowDown => (B::Digit(2), false),
            NamedKey::PageDown => (B::Digit(3), false),
            NamedKey::ArrowLeft => (B::Digit(4), false),
            NamedKey::Clear => (B::Digit(5), false),
            NamedKey::ArrowRight => (B::Digit(6), false),
            NamedKey::Home => (B::Digit(7), false),
            NamedKey::ArrowUp => (B::Digit(8), false),
            NamedKey::PageUp => (B::Digit(9), false),
            _ => return None,
        },
        _ => return None,
    };
    Some(K::Keypad { button, num_lock })
}

/// The engine's form of a key, for keys that the page handles.
fn engine_key(key: &Key) -> Option<swb_engine::Key> {
    use swb_engine::Key as K;
    Some(match key {
        Key::Character(c) => K::Character(c.to_string()),
        Key::Named(NamedKey::Space) => K::Character(" ".to_owned()),
        Key::Named(named) => match named {
            NamedKey::Tab => K::Tab,
            NamedKey::Enter => K::Enter,
            NamedKey::Escape => K::Escape,
            NamedKey::Backspace => K::Backspace,
            NamedKey::Delete => K::Delete,
            NamedKey::ArrowUp => K::ArrowUp,
            NamedKey::ArrowDown => K::ArrowDown,
            NamedKey::ArrowLeft => K::ArrowLeft,
            NamedKey::ArrowRight => K::ArrowRight,
            NamedKey::PageUp => K::PageUp,
            NamedKey::PageDown => K::PageDown,
            NamedKey::Home => K::Home,
            NamedKey::End => K::End,
            NamedKey::Insert => K::Insert,
            NamedKey::Pause => K::Pause,
            NamedKey::CapsLock => K::CapsLock,
            NamedKey::NumLock => K::NumLock,
            NamedKey::ScrollLock => K::ScrollLock,
            NamedKey::PrintScreen => K::PrintScreen,
            NamedKey::F1 => K::Function(1),
            NamedKey::F2 => K::Function(2),
            NamedKey::F3 => K::Function(3),
            NamedKey::F4 => K::Function(4),
            NamedKey::F5 => K::Function(5),
            NamedKey::F6 => K::Function(6),
            NamedKey::F7 => K::Function(7),
            NamedKey::F8 => K::Function(8),
            NamedKey::F9 => K::Function(9),
            NamedKey::F10 => K::Function(10),
            NamedKey::F11 => K::Function(11),
            NamedKey::F12 => K::Function(12),
            _ => return None,
        },
        _ => return None,
    })
}

/// The window cursor for a CSS cursor; `None` hides the cursor.
fn cursor_icon(cursor: Cursor) -> Option<CursorIcon> {
    Some(match cursor {
        Cursor::None => return None,
        Cursor::Auto | Cursor::Default => CursorIcon::Default,
        Cursor::Pointer => CursorIcon::Pointer,
        Cursor::Text => CursorIcon::Text,
        Cursor::VerticalText => CursorIcon::VerticalText,
        Cursor::Help => CursorIcon::Help,
        Cursor::Wait => CursorIcon::Wait,
        Cursor::Progress => CursorIcon::Progress,
        Cursor::Crosshair => CursorIcon::Crosshair,
        Cursor::Move => CursorIcon::Move,
        Cursor::Grab => CursorIcon::Grab,
        Cursor::Grabbing => CursorIcon::Grabbing,
        Cursor::NotAllowed => CursorIcon::NotAllowed,
        Cursor::NoDrop => CursorIcon::NoDrop,
        Cursor::ContextMenu => CursorIcon::ContextMenu,
        Cursor::Cell => CursorIcon::Cell,
        Cursor::Copy => CursorIcon::Copy,
        Cursor::Alias => CursorIcon::Alias,
        Cursor::ColResize => CursorIcon::ColResize,
        Cursor::RowResize => CursorIcon::RowResize,
        Cursor::EwResize => CursorIcon::EwResize,
        Cursor::NsResize => CursorIcon::NsResize,
        Cursor::NeswResize => CursorIcon::NeswResize,
        Cursor::NwseResize => CursorIcon::NwseResize,
        Cursor::NResize => CursorIcon::NResize,
        Cursor::EResize => CursorIcon::EResize,
        Cursor::SResize => CursorIcon::SResize,
        Cursor::WResize => CursorIcon::WResize,
        Cursor::NeResize => CursorIcon::NeResize,
        Cursor::NwResize => CursorIcon::NwResize,
        Cursor::SeResize => CursorIcon::SeResize,
        Cursor::SwResize => CursorIcon::SwResize,
        Cursor::AllScroll => CursorIcon::AllScroll,
        Cursor::ZoomIn => CursorIcon::ZoomIn,
        Cursor::ZoomOut => CursorIcon::ZoomOut,
    })
}

/// Sets the primary selection (Linux), which a middle click pastes.
#[cfg(target_os = "linux")]
fn set_primary(clipboard: &mut arboard::Clipboard, text: String) -> Result<(), arboard::Error> {
    use arboard::{LinuxClipboardKind, SetExtLinux};
    clipboard
        .set()
        .clipboard(LinuxClipboardKind::Primary)
        .text(text)
}

/// Other platforms have no primary selection.
#[cfg(not(target_os = "linux"))]
fn set_primary(_clipboard: &mut arboard::Clipboard, _text: String) -> Result<(), arboard::Error> {
    Ok(())
}

/// Renders what the browser window would show for `page` (toolbar included)
/// at a window size in CSS px. Used by headless mode to test the user
/// interface without a display.
pub(crate) fn render_window(page: &mut Page, window: Size, scale: f32) -> Result<Pixmap> {
    let mut toolbar = Toolbar::default();
    toolbar.address.set_text(page.url().map_or("", Url::as_str));
    page.set_scroll_indicators(true);
    let (w, h) = device_size(window, scale);
    // The page area is what the window has below the toolbar's whole rows,
    // as in the GUI.
    let rows = compose::toolbar_rows(scale);
    page.set_viewport(
        Size::new(
            window.width,
            (h as f32 - rows as f32).max(1.0) / scale.max(f32::EPSILON),
        ),
        scale,
    );
    compose_window(page, &toolbar, (w.max(1), h.max(1)), scale)
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title("swb")
            .with_inner_size(LogicalSize::new(1280.0, 900.0));
        let window = match event_loop.create_window(attributes) {
            Ok(w) => Rc::new(w),
            Err(e) => {
                log::error!("cannot create window: {e}");
                event_loop.exit();
                return;
            }
        };
        let context = match softbuffer::Context::new(Rc::clone(&window)) {
            Ok(c) => c,
            Err(e) => {
                log::error!("cannot create graphics context: {e}");
                event_loop.exit();
                return;
            }
        };
        let surface = match softbuffer::Surface::new(&context, Rc::clone(&window)) {
            Ok(s) => s,
            Err(e) => {
                log::error!("cannot create surface: {e}");
                event_loop.exit();
                return;
            }
        };
        self.motion_is_logical = event_loop.is_wayland();
        self.gfx = Some(Gfx { window, surface });
        self.shown_title = None;
        self.shown_cursor = ShownCursor::Unset;
        self.drawn = None;
        self.update_viewport();
        match self.start_url.take() {
            Some(url) => self.page.navigate(url),
            None => {
                self.toolbar.focused = true;
            }
        }
        self.sync_address();
        // The first frame: `about_to_wait` finds no frame drawn.
        self.request_redraw();
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        if matches!(event, UserEvent::Network) {
            self.page.process_network();
        }
        self.process_automation(event_loop);
        // The frame decision comes at the end of the batch (`about_to_wait`).
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        self.frame_log.begin_batch();
        if matches!(cause, StartCause::ResumeTimeReached { .. }) {
            self.process_automation(event_loop);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // The last pointer move of this batch, then the wheel events of the
        // batch (they scroll once).
        self.flush_move();
        self.apply_wheel();
        // The page's event loop: the timers and other tasks that are due.
        let pump_started = self.frame_log.enabled().then(Instant::now);
        let pump = self.page.pump();
        if let Some(started) = pump_started {
            self.frame_log.add_pump(started.elapsed());
        }
        if pump.changed {
            // Tasks may have settled what a waiting request waits for.
            self.process_automation(event_loop);
        }
        // A script may have changed the cursor under a still pointer
        // (the game sets `canvas.style.cursor` in its frames).
        self.refresh_cursor();
        // The window follows the page's fullscreen state (the pump ran the
        // rendering update that applies a request).
        self.sync_fullscreen();
        // The pointer lock that the page asked for or ended (the pump ran
        // the rendering update that applies the calls).
        self.sync_pointer_lock();
        // One frame decision per batch, after the pump and the input
        // (ADR 0040 section 2).
        self.sync_address();
        self.sync_window_hidden();
        let frame = self.frame_wanted();
        if frame {
            self.request_redraw();
        }
        // Wake up when the next task is due or a waiting automation request
        // times out; otherwise wait for input or the network. A due time
        // that the pump could not consume does not spin the loop.
        let deadline = self.automation.as_ref().and_then(Automation::next_deadline);
        let deadline = earliest(deadline, self.page.next_task_instant());
        // The fullscreen notice goes away on time: the loop wakes up then
        // (no timer thread, no busy loop).
        let deadline = earliest(deadline, self.notice_deadline());
        let deadline = wake_deadline(deadline, Instant::now(), pump.changed || frame);
        event_loop.set_control_flow(deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
        let page = &self.page;
        self.frame_log.end_batch(frame, || page.media_counters());
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                if let WindowEvent::Resized(size) = event {
                    self.window_pixels = (size.width, size.height);
                }
                // The page's pointer state comes first: a new viewport
                // moves the content under the pointer.
                self.flush_move();
                self.update_viewport();
                self.read_minimized();
                self.frame_failed = false;
            }
            WindowEvent::Occluded(occluded) => {
                // Fully covered or minimized, where the platform says so:
                // the videos convert no frames (`about_to_wait`).
                self.occluded = occluded;
                self.read_minimized();
                self.frame_failed = false;
            }
            WindowEvent::Focused(focused) => {
                // The release of the Escape that left fullscreen may never
                // come (the window lost the focus first): a later release
                // belongs to the page.
                if !focused {
                    self.swallow_escape_release = false;
                    self.lock_focus_lost();
                }
                self.window_focused = focused;
                self.read_minimized();
            }
            WindowEvent::RedrawRequested => {
                // winit delivers the redraw after the turn's window events
                // and before `about_to_wait`: the frame shows the pending
                // move and wheel of this batch, instead of a second frame
                // after them.
                self.flush_move();
                self.apply_wheel();
                if let Err(e) = self.redraw() {
                    log::error!("redraw failed: {e:#}");
                    self.frame_failed = true;
                }
            }
            WindowEvent::Ime(ime) => self.ime_event(ime),
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => {
                // winit makes up presses for the keys that are down when the
                // window gets the focus: the page gets no `keydown` for
                // them (Chromium sends none). Synthetic releases stay: they
                // end a key that the window lost.
                if is_synthetic && event.state == ElementState::Pressed {
                    return;
                }
                self.frame_log.counts_mut().keys += 1;
                self.before_input(Input::Key);
                self.handle_key(event_loop, &event);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.frame_log.counts_mut().moves += 1;
                self.handle_cursor_moved(position);
            }
            WindowEvent::CursorLeft { .. } => {
                self.pointer_inside = false;
                self.before_input(Input::Leave);
                self.page.mouse_leave();
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let counts = self.frame_log.counts_mut();
                match state {
                    ElementState::Pressed => counts.presses += 1,
                    ElementState::Released => counts.releases += 1,
                }
                self.before_input(Input::Button);
                self.handle_mouse_button(button, state);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                self.frame_log.counts_mut().wheels += 1;
                self.before_input(Input::Wheel);
                if self.modifiers.control_key() {
                    self.zoom_wheel(delta);
                } else {
                    self.scroll_wheel(delta);
                }
            }
            _ => {}
        }
        self.sync_page_focus();
        self.sync_pointer_lock();
        self.sync_ime();
    }

    /// The raw motion of the mouse: the relative motion of a locked pointer
    /// (it has no edge, and a grab that confines the cursor still reports it).
    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event
            && self.pointer_grabbed()
        {
            self.batch.add_motion(delta);
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.release_grab();
    }
}

/// The window rows `rows` as rectangles of the window's width `width`, for
/// `present_with_damage`.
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

/// The end of the fullscreen notice that ends at `until` without a lock
/// notice. A lock notice (ends at `lock`) that overlaps it hides it, so the
/// fullscreen notice then gets its full time after the lock notice.
fn fullscreen_notice_end(until: Instant, lock: Option<Instant>) -> Instant {
    match lock {
        // The lock notice (POINTER_LOCK_NOTICE long) ends after the
        // fullscreen notice began and began before it ended.
        Some(lock) if lock + FULLSCREEN_NOTICE > until && lock < until + POINTER_LOCK_NOTICE => {
            until.max(lock + FULLSCREEN_NOTICE)
        }
        _ => until,
    }
}

/// The notice at `now`: `lock` and `fullscreen` are the ends of the notices
/// of a held grab and of a fullscreen page. The lock notice has priority.
fn notice_at(now: Instant, lock: Option<Instant>, fullscreen: Option<Instant>) -> Option<Notice> {
    if lock.is_some_and(|until| now < until) {
        Some(Notice::PointerLock)
    } else if fullscreen.is_some_and(|until| now < fullscreen_notice_end(until, lock)) {
        Some(Notice::Fullscreen)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_page_scrolls_the_wheel_and_the_keys_smoothly() {
        let config = PageConfig {
            fetcher: Arc::new(swb_net::NetworkFetcher::new()),
            notify: Arc::new(|| {}),
            network_threads: 1,
            scripts_allowed: false,
        };
        let mut page = Page::new(
            config,
            FontContext::for_tests(),
            Size::new(100.0, 100.0),
            1.0,
        );
        assert!(!page.smooth_user_scroll(), "off until the window asks");
        configure_window_page(&mut page);
        assert!(page.smooth_user_scroll());
    }

    #[test]
    fn the_fullscreen_notice_gets_its_full_time_after_the_lock_notice() {
        let t0 = Instant::now();
        let s = Duration::from_secs;
        // Fullscreen entered at t0 (ends t0+4), a lock at t0+1 (ends t0+5).
        let (fs, lock) = (Some(t0 + s(4)), Some(t0 + s(5)));
        assert_eq!(notice_at(t0 + s(2), lock, fs), Some(Notice::PointerLock));
        // The old composer lost it here: the fullscreen notice shows.
        assert_eq!(notice_at(t0 + s(6), lock, fs), Some(Notice::Fullscreen));
        assert_eq!(notice_at(t0 + s(8), lock, fs), Some(Notice::Fullscreen));
        assert_eq!(notice_at(t0 + s(9), lock, fs), None);
        assert_eq!(
            fullscreen_notice_end(t0 + s(4), lock),
            t0 + s(9),
            "four seconds after the lock notice"
        );
        // No lock: the fullscreen notice ends on time.
        assert_eq!(notice_at(t0 + s(3), None, fs), Some(Notice::Fullscreen));
        assert_eq!(notice_at(t0 + s(4), None, fs), None);
        // A lock notice that began after the fullscreen notice ended.
        assert_eq!(
            fullscreen_notice_end(t0 + s(4), Some(t0 + s(10))),
            t0 + s(4)
        );
        assert_eq!(notice_at(t0, None, None), None);
    }

    #[test]
    fn a_window_is_hidden_when_it_has_no_pixels_or_the_platform_says_so() {
        assert!(!window_hidden((1280, 900), false, None));
        assert!(!window_hidden((1280, 900), false, Some(false)));
        assert!(window_hidden((0, 900), false, None), "no width");
        assert!(window_hidden((1280, 0), false, None), "no height");
        assert!(window_hidden((1280, 900), true, None), "occluded");
        assert!(window_hidden((1280, 900), false, Some(true)), "minimized");
    }

    #[test]
    fn a_window_position_maps_to_the_page_at_the_page_scale() {
        let at = |x: f64, y: f64, rows: f32, scale: f32| {
            window_to_page(PhysicalPosition::new(x, y), rows, scale)
        };
        // Scale 1: the toolbar's 40 rows come off.
        assert_eq!(at(100.0, 140.0, 40.0, 1.0), (100.0, 100.0));
        // 150 % at desktop scale 1: 150 device px are 100 CSS px.
        assert_eq!(at(150.0, 40.0 + 150.0, 40.0, 1.5), (100.0, 100.0));
        // 67 %: the toolbar keeps its 40 device px, the page is larger.
        let (x, y) = at(200.0, 40.0 + 200.0, 40.0, 2.0 / 3.0);
        assert!(
            (x - 300.0).abs() < 1e-3 && (y - 300.0).abs() < 1e-3,
            "{x} {y}"
        );
        // Desktop scale 2 and zoom 1.1: the toolbar is 80 rows, the scale 2.2.
        let (x, y) = at(220.0, 80.0 + 220.0, 80.0, 2.0 * 1.1);
        assert!(
            (x - 100.0).abs() < 1e-3 && (y - 100.0).abs() < 1e-3,
            "{x} {y}"
        );
        assert!(at(10.0, 10.0, 40.0, 1.5).1 < 0.0);
    }

    #[test]
    fn keypad_keys_are_keypad_keys_with_the_state_of_num_lock() {
        use swb_engine::{Key as K, KeypadButton as B};
        let key = |k: Key| keypad_key(&k);
        let character = |c: &str| Key::Character(c.into());
        assert_eq!(
            key(character("+")),
            Some(K::Keypad {
                button: B::Add,
                num_lock: true
            })
        );
        assert_eq!(
            key(character("0")),
            Some(K::Keypad {
                button: B::Digit(0),
                num_lock: true
            })
        );
        // Num Lock off: the navigation key that the digit stands for.
        assert_eq!(
            key(Key::Named(NamedKey::Insert)),
            Some(K::Keypad {
                button: B::Digit(0),
                num_lock: false
            })
        );
        assert_eq!(
            key(Key::Named(NamedKey::PageUp)),
            Some(K::Keypad {
                button: B::Digit(9),
                num_lock: false
            })
        );
        assert_eq!(key(character("a")), None);
        assert_eq!(key(character("10")), None);
        assert_eq!(key(Key::Named(NamedKey::F1)), None);
    }

    #[test]
    fn a_typed_numpad_key_is_a_keypad_key_for_the_page() {
        use swb_engine::{Key as K, KeypadButton as B};
        let five = Key::Character("5".into());
        // As for its `keyup`: location 3, `Numpad5`.
        assert_eq!(
            typed_key(KeyLocation::Numpad, &five, "5"),
            K::Keypad {
                button: B::Digit(5),
                num_lock: true
            }
        );
        assert_eq!(
            typed_key(KeyLocation::Numpad, &Key::Character(".".into()), "."),
            K::Keypad {
                button: B::Decimal,
                num_lock: true
            }
        );
        // The main keyboard's digit is a character.
        assert_eq!(
            typed_key(KeyLocation::Standard, &five, "5"),
            K::Character("5".into())
        );
    }

    #[test]
    fn the_function_keys_pause_and_the_lock_keys_reach_the_page() {
        let named = |key| engine_key(&Key::Named(key));
        assert_eq!(named(NamedKey::F1), Some(swb_engine::Key::Function(1)));
        assert_eq!(named(NamedKey::F10), Some(swb_engine::Key::Function(10)));
        assert_eq!(named(NamedKey::F12), Some(swb_engine::Key::Function(12)));
        assert_eq!(named(NamedKey::Pause), Some(swb_engine::Key::Pause));
        assert_eq!(named(NamedKey::Insert), Some(swb_engine::Key::Insert));
        assert_eq!(named(NamedKey::CapsLock), Some(swb_engine::Key::CapsLock));
        // F5 goes to the page first; it reloads when the page did not
        // handle it (`App::reload_key`).
        assert_eq!(named(NamedKey::F5), Some(swb_engine::Key::Function(5)));
    }

    #[test]
    fn a_wake_up_that_changed_nothing_waits_at_least_the_idle_floor() {
        let past = Instant::now();
        let now = past + Duration::from_millis(5);
        let soon = now + Duration::from_millis(1);
        let later = now + Duration::from_millis(30);
        // Nothing is due: wait for input.
        assert_eq!(wake_deadline(None, now, false), None);
        assert_eq!(wake_deadline(None, now, true), None);
        // A due time in the past that nothing consumed: not at once.
        assert_eq!(
            wake_deadline(Some(past), now, false),
            Some(now + MIN_IDLE_WAKE)
        );
        assert_eq!(
            wake_deadline(Some(soon), now, false),
            Some(now + MIN_IDLE_WAKE)
        );
        // A wake-up that ran a task or drew a frame goes on at the due time.
        assert_eq!(wake_deadline(Some(past), now, true), Some(past));
        // A due time beyond the floor is kept.
        assert_eq!(wake_deadline(Some(later), now, false), Some(later));
    }
}
