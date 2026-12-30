//! The windowed browser: a winit window, its screen, the toolbar
//! and the page. On macOS the window has tabs (`tabs.rs`), each with its page on a
//! thread of its own (ADR 0191); on other systems the one page is on this thread. The
//! window knows its pages by [`view::View`].

mod automation;
#[cfg(target_os = "macos")]
mod card;
mod chrome;
mod clipboard;
mod command;
mod compose;
mod downloads;
mod find;
#[cfg_attr(
    not(target_os = "macos"),
    allow(dead_code, reason = "only macOS has pages on other threads")
)]
mod frame;
mod framelog;
mod host;
mod ime;
mod input_batch;
mod lock;
#[cfg(target_os = "macos")]
mod mac;
mod overlay;
mod pointer;
mod profile;
mod remember;
mod screen;
mod scroll;
mod suggest;
mod tabs;
mod toolbar;
mod view;

use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use swb_automation::Automation;
use swb_engine::{
    ClockMode, Cursor, FindStep, Modifiers, Page, PageClock, Pixmap, Point, Size, TextEdit, Url,
    ZoomStep,
};
use swb_net::Fetcher;
use swb_text::FontContext;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{
    DeviceEvent, DeviceId, ElementState, KeyEvent, MouseScrollDelta, StartCause, TouchPhase,
    WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyCode, KeyLocation, ModifiersState, NamedKey, PhysicalKey, SmolStr};
use winit::window::{CursorGrabMode, CursorIcon, Window, WindowId};

use crate::url_input::{parse_address, parse_address_or_search};
use command::Command;
use compose::{Composer, ToolbarKey, compose_window, device_size};
use framelog::FrameLog;
use host::{News, Place};
use input_batch::{Input, InputBatch};
use lock::{EscapeTarget, escape_target};
use pointer::StripPress;
use screen::{Frame, Screen};
use tabs::{PageMaker, PageParts, Tabs};
use toolbar::{Notice, Toolbar};
use view::{UiFonts, View};

/// True on macOS, where the shortcuts and the editing keys are others.
const MAC: bool = cfg!(target_os = "macos");

/// True for the browser UI with tabs in the title bar, the menu bar and the
/// commands of `command.rs` (macOS). Other systems have the plain toolbar and one
/// page.
pub(crate) const BROWSER_UI: bool = MAC;

/// True where each page has a thread of its own (ADR 0191). `SWB_PAGE_THREADS=off` in the
/// environment turns it off, to compare.
fn page_threads() -> bool {
    MAC && std::env::var_os("SWB_PAGE_THREADS").is_none_or(|v| v != "off")
}

/// How long the window shows the page of the last tab while the next one has no frame.
const OLD_PAGE: Duration = Duration::from_millis(150);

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

/// The time to the next try after the window took no frame ([`Frame::Later`]).
const BUSY_WINDOW: Duration = Duration::from_millis(16);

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
#[derive(Debug, Clone)]
enum UserEvent {
    /// The page of the tab with this number has something: from the network or another
    /// thread if it is on the thread of the window, else for the window.
    Page(u32),
    /// An automation request arrived.
    Automation,
    /// The window can take a frame again.
    Screen,
    /// The user chose the menu item with this number.
    #[cfg(target_os = "macos")]
    Menu(u32),
    /// Another application opens this URL.
    #[cfg(target_os = "macos")]
    OpenUrl(String),
    /// The user did something in the panel for the request with this number, for a date or a
    /// color.
    #[cfg(target_os = "macos")]
    Picked(u32, swb_macos::Pick),
    /// The thread of the download with this number says something.
    Download(u32, downloads::News),
}

/// A press or a release of a key.
#[derive(Clone)]
struct KeyPress {
    logical_key: Key,
    physical_key: PhysicalKey,
    location: KeyLocation,
    text: Option<SmolStr>,
    pressed: bool,
    repeat: bool,
}

impl KeyPress {
    fn of(event: KeyEvent) -> KeyPress {
        KeyPress {
            logical_key: event.logical_key,
            physical_key: event.physical_key,
            location: event.location,
            text: event.text,
            pressed: event.state == ElementState::Pressed,
            repeat: event.repeat,
        }
    }
}

/// Runs the GUI until the window is closed. With `remote_port`, also runs
/// the automation server. With `keep`, the browser on macOS uses the profile
/// (ADR 0164).
pub(crate) fn run(
    fetcher: Arc<dyn Fetcher>,
    fonts: fn() -> FontContext,
    start_url: Option<Url>,
    remote_port: Option<u16>,
    (javascript, animations): (bool, bool),
    now: Option<f64>,
    (audio_output, keep): (bool, bool),
) -> Result<()> {
    let mut builder = EventLoop::<UserEvent>::with_user_event();
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        builder.with_default_menu(false);
        // A window for a program does not take the keyboard from the user.
        builder.with_activate_ignoring_other_apps(remote_port.is_none());
    }
    let event_loop = builder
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
            let mut automation = Automation::start(port, wake)
                .with_context(|| format!("cannot start the automation server on port {port}"))?;
            if BROWSER_UI {
                automation.serve_window();
            }
            crate::print_server_address(automation.port())?;
            Some(automation)
        }
        None => None,
    };
    // A page on the main thread: its stack limit must be enough
    // for JavaScript (ADR 0028 section 2). Without it, the page keeps
    // JavaScript off whatever sets it.
    let threads = page_threads();
    let scripts_allowed = threads || crate::stack::main_stack_is_enough();
    if !scripts_allowed {
        log::warn!(
            "the stack limit of the process is below {} MiB: JavaScript stays off{}",
            crate::stack::MIN_MAIN_STACK / (1024 * 1024),
            crate::stack::LIMIT_HINT
        );
    }
    #[cfg(target_os = "macos")]
    let native = mac::Native::new(&proxy);
    let mut app = App::new(
        PageMaker {
            parts: PageParts {
                fetcher,
                fonts,
                scripts_allowed,
                javascript,
                animations,
                dark: false,
                clock: PageClock::new(ClockMode::Real, now).seed(),
                // The media elements that play with audio join one mixer (M14 feature
                // 8, ADR 0047 section 8). The device opens when an element first plays
                // with audio; no server or no device leaves the elements on the silent
                // output.
                #[cfg(feature = "media")]
                audio: audio_output.then(swb_media::output::Output::pipewire),
                local_storage: swb_engine::SharedStorage::default(),
                broadcasts: swb_engine::BroadcastGroup::default(),
                windows: swb_engine::WindowGroup::default(),
                databases: swb_engine::databases_in_memory(),
                zooms: swb_engine::ZoomHosts::default(),
            },
            proxy,
            threads,
            #[cfg(target_os = "macos")]
            dialogs: native.as_ref().map(mac::Native::dialogs),
            #[cfg(not(target_os = "macos"))]
            dialogs: None,
            clipboard: clipboard::SharedClipboard::default(),
        },
        start_url,
    );
    // Without the feature `media` there is nothing to play.
    #[cfg(not(feature = "media"))]
    let _ = audio_output;
    #[cfg(target_os = "macos")]
    {
        app.native = native;
    }
    app.automation = automation;
    if BROWSER_UI
        && keep
        && let Some(profile) = profile::default_dir().and_then(|dir| profile::Profile::open(&dir))
    {
        app.use_profile(profile);
    }
    event_loop.run_app(&mut app).context("event loop failed")?;
    Ok(())
}

struct Gfx {
    /// Before `window`: it must go first.
    screen: Screen,
    window: Rc<Window>,
}

struct App {
    /// The page of the active tab.
    page: View,
    /// The tabs, with the pages of the others.
    tabs: Tabs,
    maker: PageMaker,
    ui_fonts: UiFonts,
    /// What the browser keeps after it ends; `None` for a browser that keeps
    /// nothing.
    profile: Option<profile::Profile>,
    /// The URL of the page that the history has.
    visited: Option<String>,
    /// When the profile got the list of the tabs.
    session_at: Instant,
    downloads: downloads::Downloads,
    /// The press of the left button in the tab strip.
    strip_press: Option<StripPress>,
    /// The user closed the last tab.
    quit: bool,
    #[cfg(target_os = "macos")]
    native: Option<mac::Native>,
    /// The tab whose page has a panel for a date or a color open, and the number of the
    /// page's request.
    #[cfg(target_os = "macos")]
    picking: Option<(u32, u32)>,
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
    /// nothing else: swb has no autoscroll or paste).
    page_aux_pressed: [bool; 2],
    /// The pointer is over the window (a move since the last `CursorLeft`).
    pointer_inside: bool,
    /// The system clipboard, shared with the pages'.
    clipboard: clipboard::SharedClipboard,
    /// Input came that can move the caret: [`App::place_candidates`].
    caret_moved: bool,
    /// The page was asked where the caret is.
    caret_asked: bool,
    /// The context menu for the last press may still open.
    menu_wanted: bool,
    automation: Option<Automation>,
    /// The pointer move and the wheel delta that the current batch of
    /// window events left for its end (ADR 0040 section 1).
    batch: InputBatch,
    /// The last wheel event was a step of a mouse wheel, which the page scrolls
    /// over some frames. On macOS a trackpad, or a mouse that scrolls as one,
    /// gives pixels, and the page follows them at once.
    wheel_notches: bool,
    /// What the last frame showed besides the page; `None` before the first
    /// frame. A frame is drawn when it differs from the state now, or when
    /// the page's frame is outdated (ADR 0040 section 2).
    drawn: Option<FrameKey>,
    /// True after a frame failed (the surface or the buffer): no frame is
    /// requested until the window changes or the user's next input, so a
    /// lasting failure does not loop and a passing one does not leave the
    /// window stale.
    frame_failed: bool,
    /// The window took no frame ([`Frame::Later`]): no other one before this.
    next_frame: Option<Instant>,
    /// The page title that the window title shows (`None`: not set yet).
    shown_title: Option<String>,
    /// The mouse cursor that the window shows (ADR 0040 section 4).
    shown_cursor: ShownCursor,
    /// The input of the current batch of window events, for the frame log.
    frame_log: FrameLog,
    /// The kept pixmaps of the frame (`None` before the first frame).
    composer: Option<Composer>,
    /// The run of the frames that the window takes ([`frame::PageFrame::run`]).
    run: u32,
    /// Until when the window shows the page of the last tab.
    old_page_until: Option<Instant>,
    /// The scroll offset of the page in the last frame of the window
    /// ([`scroll::WindowScroll`]).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "macOS only"))]
    scroll_shown: Option<Point>,
    /// The text that an input method composes in the page (`ime.rs`).
    composition: ime::Composition,
    /// The window allows input methods that show candidates (`ime.rs`).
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
    /// The raw mouse motion is in logical px already (Wayland, macOS), else in device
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
    overlay: Option<overlay::Overlay>,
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
    fn new(maker: PageMaker, start_url: Option<Url>) -> Self {
        let tabs = Tabs::new();
        let page = View::new(&maker, tabs.slots.active_id());
        let clipboard = maker.clipboard.clone();
        App {
            page,
            tabs,
            ui_fonts: UiFonts::new(maker.parts.fonts),
            maker,
            profile: None,
            visited: None,
            session_at: Instant::now(),
            downloads: downloads::Downloads::default(),
            strip_press: None,
            quit: false,
            #[cfg(target_os = "macos")]
            native: None,
            #[cfg(target_os = "macos")]
            picking: None,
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
            caret_moved: false,
            caret_asked: false,
            menu_wanted: false,
            automation: None,
            batch: InputBatch::default(),
            wheel_notches: true,
            drawn: None,
            frame_failed: false,
            next_frame: None,
            shown_title: None,
            shown_cursor: ShownCursor::Unset,
            frame_log: FrameLog::new(),
            composer: None,
            run: 1,
            old_page_until: None,
            scroll_shown: None,
            composition: ime::Composition::None,
            ime_allowed: MAC,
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

    /// The wheel turned, or fingers moved on the trackpad.
    fn wheel(&mut self, delta: MouseScrollDelta, phase: TouchPhase) {
        self.frame_log.counts_mut().wheels += 1;
        self.before_input(Input::Wheel);
        // Only macOS says for sure when a gesture ends.
        if MAC {
            self.batch.note_phase(phase);
        }
        // On macOS Ctrl + wheel scrolls (it is the zoom of the system).
        if self.modifiers.control_key() && !MAC {
            self.zoom_wheel(delta);
        } else {
            self.scroll_wheel(delta);
        }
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
        self.wheel_notches = !MAC || matches!(delta, MouseScrollDelta::LineDelta(..));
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
        if !self.in_toolbar(self.cursor.y) || self.pointer_grabbed() {
            let place = self.place(self.cursor);
            self.page.tell(move |h| {
                let (x, y) = place.on(&h.page);
                h.page.zoom_wheel(x, y.max(0.0), wheel_units);
            });
        }
    }

    /// Scrolls by the whole pixels of the wheel delta collected since the
    /// last batch of events: over the page, the innermost scroll container
    /// under the pointer that can scroll in that direction, else the page;
    /// over the toolbar, the page.
    ///
    /// The page hears of the start of a trackpad gesture before the scroll
    /// and of its end after it.
    fn apply_wheel(&mut self) {
        let gesture = self.batch.take_gesture();
        if gesture == Some(true) {
            self.page.wheel_gesture(true);
        }
        self.scroll_by_wheel();
        if gesture == Some(false) {
            self.page.wheel_gesture(false);
        }
    }

    /// The scroll of [`Self::apply_wheel`].
    fn scroll_by_wheel(&mut self) {
        let (whole_x, whole_y) = self.batch.take_wheel();
        if whole_x == 0.0 && whole_y == 0.0 {
            return;
        }
        // A locked pointer's wheel goes to the locked element, wherever
        // a confined cursor is.
        let over_page = !self.in_toolbar(self.cursor.y) || self.pointer_grabbed();
        let place = over_page.then(|| self.place(self.cursor));
        self.page
            .wheel(place, (whole_x, whole_y), self.wheel_notches);
    }

    /// Notes an input event and applies the pointer move that it must see
    /// (ADR 0040 section 1).
    fn before_input(&mut self, input: Input) {
        // The user's input tries a failed frame again.
        self.frame_failed = false;
        self.caret_moved |= matches!(input, Input::Key | Input::Button);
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
            toolbar: ToolbarKey::of(self.page.state().toolbar(), &self.toolbar),
            status: self.page.state().status().map(str::to_owned),
            notice: self.notice(),
            overlay: self.toolbar.overlay(),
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
        if self.frame_failed || self.next_frame.is_some_and(|at| at > Instant::now()) {
            return false;
        }
        let Some(key) = self.frame_key() else {
            return false;
        };
        if key.size.0 == 0 || key.size.1 == 0 {
            return false;
        }
        self.drawn.as_ref() != Some(&key)
            || self.page_has_frame()
            || self.scroll_due().is_some_and(|due| due <= Instant::now())
    }

    /// When the window shows its own scroll of the page, if the page does not come first
    /// ([`scroll`]).
    #[cfg_attr(not(target_os = "macos"), allow(clippy::unused_self))]
    fn scroll_due(&self) -> Option<Instant> {
        #[cfg(target_os = "macos")]
        let due = {
            let gaps = self.composer.as_ref().is_some_and(|c| c.gaps);
            let refresh = self.gfx.as_ref()?.screen.refresh();
            let scroll = self.page.window_scroll();
            scroll.due(self.scroll_shown?, refresh, gaps)
        };
        #[cfg(not(target_os = "macos"))]
        let due = None;
        due
    }

    /// True if the page has something new to show.
    fn page_has_frame(&self) -> bool {
        #[cfg(target_os = "macos")]
        let has = self.page.has_frames();
        #[cfg(not(target_os = "macos"))]
        let has = self.page.frame_outdated();
        has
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

    /// True while the modifier of the browser's shortcuts is down: Command on
    /// macOS, Ctrl on other systems.
    fn command_key(&self) -> bool {
        if MAC {
            self.modifiers.super_key()
        } else {
            self.modifiers.control_key()
        }
    }

    /// Gives the page a key that nothing else took ([`host::Host::press`]).
    fn give_key(&mut self, event: &KeyPress, step: Option<History>) {
        let modifiers = self.engine_modifiers();
        let key = engine_key_of(event);
        let own = key.map_or(modifiers, |key| self.key_modifiers(&key, true));
        let event = event.clone();
        self.page.tell(move |h| match step {
            Some(step) if !h.page.has_editable_focus() => step.take(&mut h.page),
            _ => h.press(&event, modifiers, own),
        });
        self.sync_address();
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

    /// The CSS viewport of a page at zoom 1 (ADR 0063 section 1) and the
    /// desktop scale D: the window below the toolbar in device px times
    /// `1 / D` in `f32` (not divided by D: Chromium's rule, and the product of
    /// the zoom's own `1 / Z` goes on from it). A page applies its zoom itself.
    fn viewport_at_zoom_1(&self) -> (Size, f32) {
        let scale = self.scale();
        let (width, height) = match &self.gfx {
            Some(gfx) => {
                let pixels = gfx.window.inner_size();
                (pixels.width as f32, pixels.height as f32)
            }
            None => (SIZE_WITHOUT_WINDOW.width, SIZE_WITHOUT_WINDOW.height),
        };
        let inverse = 1.0 / scale;
        let area = (height - self.toolbar_rows()).max(1.0);
        let viewport = Size::new((width * inverse).max(1.0), (area * inverse).max(1.0));
        (viewport, scale)
    }

    /// Gives the page the viewport of the window.
    fn update_viewport(&mut self) {
        let (viewport, scale) = self.viewport_at_zoom_1();
        let target = self.frame_target();
        self.page.set_viewport(viewport, scale, target);
        self.follow_display();
    }

    /// How the window takes the frames of the page.
    fn frame_target(&self) -> Option<frame::Target> {
        let gfx = self.gfx.as_ref()?;
        let size = gfx.window.inner_size();
        let area = compose::page_area(
            (size.width, size.height),
            self.scale(),
            !self.fullscreen_shown,
        );
        gfx.screen.target(area)
    }

    /// Gives the page the frame rate of the display that has the window. Linux
    /// keeps the 60 Hz of the page.
    fn follow_display(&mut self) {
        if !cfg!(target_os = "macos") {
            return;
        }
        let Some(gfx) = &mut self.gfx else { return };
        let rate = gfx
            .window
            .current_monitor()
            .and_then(|m| m.refresh_rate_millihertz())
            .filter(|rate| *rate > 0)
            .map_or(60.0, |rate| f64::from(rate) / 1000.0);
        gfx.screen.set_refresh(Duration::from_secs_f64(1.0 / rate));
        self.page.set_frame_rate(rate);
    }

    /// A window position (device px) for the page.
    fn place(&self, position: PhysicalPosition<f64>) -> Place {
        Place {
            position,
            rows: self.toolbar_rows(),
            scale: self.scale(),
        }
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

    /// A window position (device px) in CSS px of the toolbar, at the
    /// desktop scale D.
    fn toolbar_point(&self, position: PhysicalPosition<f64>) -> (f32, f32) {
        let scale = self.scale();
        (position.x as f32 / scale, position.y as f32 / scale)
    }

    /// A rectangle of the page in CSS px of the window.
    fn page_rect_in_window(&self, rect: swb_layout::Rect) -> swb_layout::Rect {
        let zoom = self.page.shown_zoom() as f32;
        swb_layout::Rect::new(
            rect.x * zoom,
            rect.y * zoom + self.toolbar_rows() / self.scale(),
            rect.width * zoom,
            rect.height * zoom,
        )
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
                self.close_find();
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
            let text = self.page.url().map_or("", Url::as_str);
            let blank = BROWSER_UI && text == "about:blank";
            let text = if blank { "" } else { text }.to_owned();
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
        let text = self.toolbar.address.text();
        let url = if BROWSER_UI {
            parse_address_or_search(text)
        } else {
            parse_address(text)
        };
        match url {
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

        self.next_frame = None;
        // The layers stay between frames; a new window size or scale makes
        // new ones (ADR 0040 section 5).
        let size = (w.get(), h.get());
        let toolbar = !self.fullscreen_shown;
        if !self
            .composer
            .as_ref()
            .is_some_and(|c| c.fits(size, scale) && c.has_toolbar() == toolbar)
        {
            let empty = self.composer.take().is_some() && gfx.screen.keeps_no_page();
            self.composer = Some(Composer::with_toolbar(size, scale, toolbar)?);
            if empty {
                self.new_run();
            }
        }
        let notice = self.notice();
        if let Some(composer) = &mut self.composer {
            composer.set_notice(notice);
        }
        let shown = self.show_frame((w, h))?;
        let (render, composed) = match shown {
            Frame::Shown { render, composed } => (render, composed),
            Frame::Later => {
                self.drawn = None;
                self.next_frame = Some(Instant::now() + BUSY_WINDOW);
                return Ok(());
            }
            Frame::Lost => {
                self.composer = None;
                self.new_run();
                return Ok(());
            }
        };
        let damage = self.composer.as_ref().and_then(|c| c.damage.as_ref());
        self.frame_log.frame(started, render, composed, damage);
        if let Some(page) = self.page.page() {
            self.frame_log.sync(|| page.media_sync_samples());
        }
        self.drawn = self.frame_key();
        Ok(())
    }

    /// Shows the page and the toolbar as they are now.
    #[cfg(not(target_os = "macos"))]
    fn show_frame(&mut self, size: (NonZeroU32, NonZeroU32)) -> Result<Frame> {
        let (Some(gfx), Some(composer)) = (&mut self.gfx, &mut self.composer) else {
            return Ok(Frame::Later);
        };
        let page = self.page.page().context("a page on another thread")?;
        gfx.screen
            .present(&gfx.window, size, composer, (page, &self.toolbar))
    }

    /// Shows the last frame of the page with the toolbar as it is now.
    #[cfg(target_os = "macos")]
    fn show_frame(&mut self, size: (NonZeroU32, NonZeroU32)) -> Result<Frame> {
        let frames = self.page.take_frames(self.run);
        if !frames.is_empty() {
            self.old_page_until = None;
            // A scroll or a script can move the field during a composition.
            self.caret_moved |= self.composition != ime::Composition::None;
        }
        for frame in &frames {
            self.frame_log.sync(|| frame.sync.clone());
        }
        self.page.step_wheel();
        let scroll = self.page.window_scroll().offset();
        let state = self.page.state();
        let mut ui = compose::Ui {
            toolbar: &self.toolbar,
            state: state.toolbar(),
            status: state.status().map(str::to_owned),
            fonts: self.ui_fonts.with(&mut self.page),
        };
        let (Some(gfx), Some(composer)) = (&mut self.gfx, &mut self.composer) else {
            return Ok(Frame::Later);
        };
        let shown = gfx
            .screen
            .present(&gfx.window, size, composer, (frames, scroll, &mut ui))?;
        self.scroll_shown = scroll;
        Ok(shown)
    }

    /// The frames of the page start again, without textures.
    fn new_run(&mut self) {
        self.run = self.run.wrapping_add(1);
        self.page.forget_frames();
        self.drawn = None;
    }

    /// Another page is in the window: its first frame comes soon, and until then the
    /// window shows the last one of the old page, for a short time.
    fn new_page_in_window(&mut self) {
        self.composer = None;
        self.caret_asked = false;
        self.menu_wanted = false;
        self.new_run();
        self.old_page_until = Some(Instant::now() + OLD_PAGE);
    }

    /// Asks the page for its next frame if the window can take one. Returns true if the
    /// window has something new to show and can show it.
    fn next_frame_wanted(&mut self) -> bool {
        #[cfg(target_os = "macos")]
        {
            if self.old_page_until.is_some_and(|at| at <= Instant::now()) {
                self.old_page_until = None;
                self.drawn = None;
                if let Some(gfx) = &mut self.gfx {
                    gfx.screen.forget_page();
                }
                if let Some(composer) = &mut self.composer {
                    composer.forget_page();
                }
            }
            let target = self.frame_target().filter(|_| {
                let (width, height) = self.window_pixels;
                width > 0 && height > 0 && !self.frame_failed
            });
            if let Some(target) = target
                && self.gfx.as_mut().is_some_and(|gfx| gfx.screen.ready())
            {
                self.page.ask_frame(self.run, target);
            }
            let ahead = self.page.take_ahead(self.run);
            if !ahead.is_empty()
                && let Some(gfx) = &mut self.gfx
            {
                gfx.screen.take_ahead(ahead);
            }
        }
        // A window that has no place for a frame yet wakes the loop when it does.
        self.frame_wanted() && self.gfx.as_mut().is_none_or(|gfx| gfx.screen.ready())
    }

    /// Takes the requests of the automation server.
    fn process_automation(&mut self, event_loop: &ActiveEventLoop) {
        if self.automation.is_none() {
            return;
        }
        // A request reads the page's pointer state.
        self.flush_move();
        let Some(automation) = &mut self.automation else {
            return;
        };
        for request in automation.receive() {
            self.page.tell(move |h| h.request(request));
        }
        if automation.close_requested() {
            automation.finish_close();
            event_loop.exit();
        }
        let requests = automation.take_window_requests();
        for request in requests {
            self.window_request(event_loop, request);
        }
    }

    /// Does what the pages want from the window.
    fn hear_pages(&mut self) {
        let id = self.tabs.slots.active_id();
        let mut heard = vec![(id, self.page.take_news())];
        let parked = self.tabs.parked_mut();
        heard.extend(parked.map(|(id, page)| (id, page.take_news())));
        for (id, (news, gone)) in heard {
            for news in news {
                self.hear(id, news);
            }
            if gone {
                self.replace_page(id);
            }
        }
    }

    /// Takes over what the pages said about themselves. Their wishes wait for
    /// [`App::hear_pages`].
    fn look_at_pages(&mut self) {
        self.page.look();
        for (_, page) in self.tabs.parked_mut() {
            page.look();
        }
        self.sync_address();
    }

    /// Does what the page of the tab `id` wants from the window.
    fn hear(&mut self, id: u32, news: News) {
        // The page may have said it before the user went to another tab.
        let active = id == self.tabs.slots.active_id();
        match news {
            News::Windows(windows) if active => {
                for window in windows {
                    self.open_window(window);
                }
            }
            News::Downloads { files, empty } => self.save_downloads(id, files, empty),
            News::Files(request) => self.choose_files(id, &request),
            News::FilesTooLarge => {
                #[cfg(target_os = "macos")]
                self.say_files_too_large();
            }
            News::Choice(request) if active => self.show_choices(&request),
            #[cfg(target_os = "macos")]
            News::Picker(request) if active => match request {
                Some(request) => self.show_picker(id, &request),
                None => self.close_picker(),
            },
            News::Close => {
                if let Some(index) = self.tabs.index_of(id) {
                    self.close_by_script(index);
                }
            }
            News::Focus => {
                if let Some(index) = self.tabs.index_of(id) {
                    self.show_tab(index);
                }
            }
            News::Dialog(question, answer) => {
                if active {
                    self.end_lock();
                }
                // A tab that closed in this turn has no questions any more.
                let there = self.tabs.index_of(id).is_some();
                let dialogs = self.maker.dialogs.as_ref().filter(|_| there);
                let given = dialogs.map(|dialogs| question.ask(dialogs));
                // The page may be gone.
                let _ = answer.send(given.unwrap_or_default());
            }
            News::ReadClipboard(answer) => {
                let _ = answer.send(self.clipboard.read());
            }
            News::WriteClipboard(contents) => self.clipboard.write(&contents),
            News::Selected(text) => self.copy(text, true),
            News::Find(selected) if active => self.find_answer(selected.as_deref()),
            News::Found { text, found } if active => self.note_found(&text, found),
            News::Windows(_)
            | News::Choice(_)
            | News::Picker(_)
            | News::Find(_)
            | News::Found { .. } => {}
            News::ContextMenu(menu) => {
                #[cfg(target_os = "macos")]
                if active && std::mem::take(&mut self.menu_wanted) {
                    self.show_context_menu(*menu);
                }
                #[cfg(not(target_os = "macos"))]
                drop(menu);
            }
            News::Caret(area) => {
                self.caret_asked = false;
                if active && !self.toolbar.has_focus() {
                    let area = area.map(|area| self.page_rect_in_window(area));
                    self.tell_caret(area);
                }
            }
            News::Screenshot {
                request,
                page,
                state,
            } => self.answer_screenshot(request, page, &state),
        }
    }

    /// Tells the page when it loses or gets the keyboard focus: the window
    /// loses it, or the address bar takes it. The page then gets `blur` and
    /// `focus` and `document.hasFocus()` follows. Only a change is sent, so a
    /// page that gave the focus up itself (Tab) keeps it that way.
    fn sync_page_focus(&mut self) {
        // The page may still take the key that opens the find bar.
        if self.toolbar.find_focused()
            && self.toolbar.find.as_ref().is_some_and(find::FindBar::waits)
        {
            return;
        }
        // A panel for a date or a color belongs to the page.
        #[cfg(target_os = "macos")]
        let panel = self.picking.is_some();
        #[cfg(not(target_os = "macos"))]
        let panel = false;
        let focused = (self.window_focused || panel) && !self.toolbar.has_focus();
        if focused != self.page_focus_sent {
            self.page_focus_sent = focused;
            self.page.set_window_focus(focused);
        }
    }

    /// Runs a command of the menu bar or of a key.
    fn run_command(&mut self, event_loop: &ActiveEventLoop, command: Command) {
        self.frame_failed = false;
        match command {
            Command::NewTab => self.new_tab(),
            Command::CloseTab => self.close_tab(self.tabs.slots.active()),
            Command::ReopenTab => self.reopen_tab(),
            Command::Quit => event_loop.exit(),
            Command::Copy | Command::Cut => {
                let cut = command == Command::Cut;
                if let Some(field) = self.toolbar.field() {
                    let text = field.selected_text().to_owned();
                    if cut {
                        field.delete_selection();
                    }
                    self.copy(text, false);
                } else {
                    self.page_command(if cut { "x" } else { "c" }, false, |_| {});
                }
            }
            // The key is the whole command in a page: it has the clipboard, and
            // whether it took the text is not a reason to paste again.
            Command::Paste if !self.toolbar.has_focus() => {
                self.page_command("v", false, |_| {});
            }
            Command::Paste => {
                if let Some(text) = self.paste()
                    && let Some(field) = self.toolbar.field()
                {
                    // The fields of the browser have one line.
                    let line = text.replace(['\n', '\r'], " ");
                    field.insert(line.trim());
                }
            }
            Command::SelectAll => {
                if let Some(field) = self.toolbar.field() {
                    field.select_all();
                } else {
                    self.page_command("a", false, |h| {
                        h.page.select_all();
                    });
                }
            }
            // The address field has no toolbar to show in fullscreen.
            Command::FocusAddress => {
                if !self.fullscreen_shown {
                    self.toolbar.focused = true;
                    self.toolbar.address.select_all();
                }
            }
            Command::Find => self.open_find(true),
            Command::FindNext => self.find_step(FindStep::Next),
            Command::FindPrevious => self.find_step(FindStep::Previous),
            Command::Reload => {
                self.page_command("r", false, |h| h.page.reload());
            }
            Command::ReloadAroundCache => {
                self.page_command("R", true, |h| h.page.reload_around_cache());
            }
            Command::Back => {
                self.page.go_back();
            }
            Command::Forward => {
                self.page.go_forward();
            }
            Command::ZoomIn => self.zoom_command("=", ZoomStep::In),
            Command::ZoomOut => self.zoom_command("-", ZoomStep::Out),
            Command::ZoomReset => self.zoom_command("0", ZoomStep::Reset),
            Command::ToggleJavaScript => self.toggle_javascript(),
            Command::Bookmark => self.toggle_bookmark(),
            Command::ReopenSession => self.reopen_session(),
            #[cfg(target_os = "macos")]
            Command::ClearData => self.ask_to_clear_data(),
            // Only the menu of macOS has this command: it must ask first.
            #[cfg(not(target_os = "macos"))]
            Command::ClearData => {}
            Command::ShowDownloads => self.downloads.open = !self.downloads.open,
            Command::NextTab => self.step_tab(1),
            Command::PreviousTab => self.step_tab(-1),
            Command::SelectTab(index) => {
                if let Some(index) = command::tab_of(index, self.tabs.slots.len()) {
                    self.show_tab(index);
                }
            }
        }
        self.find_typed();
        self.sync_address();
        self.sync_page_focus();
    }

    /// Zooms the page for the command with `key`, if the page did not cancel the
    /// key.
    fn zoom_command(&mut self, key: &'static str, step: ZoomStep) {
        self.page_command(key, false, move |h| {
            h.page.zoom_step(step);
        });
    }

    /// Runs a command in the page. A page that has the focus gets the key of the command
    /// first, as in other browsers, and can cancel it ([`host::Host::takes`]).
    fn page_command(
        &mut self,
        key: &'static str,
        shift: bool,
        run: impl FnOnce(&mut host::Host) + Send + 'static,
    ) {
        let first = !self.toolbar.has_focus();
        self.page.tell(move |h| {
            if !first || !h.takes(key, shift) {
                run(h);
            }
        });
    }

    /// The state that the browser UI shows besides the address and the page's
    /// buttons.
    fn sync_look(&mut self) {
        if !BROWSER_UI {
            return;
        }
        self.sync_suggestions();
        self.toolbar.downloads = self.downloads.list();
        self.toolbar.look.tabs = self.tab_labels();
        self.toolbar.look.active = self.tabs.slots.active();
        self.toolbar.look.no_window_buttons = self
            .gfx
            .as_ref()
            .is_some_and(|gfx| gfx.window.fullscreen().is_some());
        #[cfg(target_os = "macos")]
        self.sync_menu();
    }

    /// The window is light or dark: the pages follow (`prefers-color-scheme`).
    fn set_dark(&mut self, dark: bool) {
        self.toolbar.look.dark = dark;
        self.maker.parts.dark = dark;
        self.page.set_color_scheme(dark);
        for (_, page) in self.tabs.parked_mut() {
            page.set_color_scheme(dark);
        }
    }

    fn handle_key(&mut self, event_loop: &ActiveEventLoop, event: &KeyPress) {
        if !event.pressed {
            if matches!(event.logical_key, Key::Named(NamedKey::Escape))
                && std::mem::take(&mut self.swallow_escape_release)
            {
                return;
            }
            // The page sees the release of a key (`keyup`).
            if !self.toolbar.has_focus()
                && let Some(key) = engine_key_of(event)
            {
                let modifiers = self.key_modifiers(&key, false);
                self.page.tell(move |h| {
                    h.page.key_up(&key, modifiers);
                });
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
        if BROWSER_UI
            && let Some(command) =
                Command::of_key(&event.logical_key, event.physical_key, self.modifiers)
        {
            self.run_command(event_loop, command);
            return;
        }
        let command = self.command_key();
        let history = self.history_key(event);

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
                if command && (c.eq_ignore_ascii_case("q") || c.eq_ignore_ascii_case("w")) =>
            {
                event_loop.exit();
            }
            // The address field has no toolbar to show in fullscreen: the
            // key goes to the page like any other.
            Key::Character(c)
                if command
                    && c.eq_ignore_ascii_case("l")
                    && !self.fullscreen_shown
                    && !self.pointer_grabbed() =>
            {
                self.toolbar.focused = true;
                self.toolbar.address.select_all();
            }
            Key::Character(c) if command && c.eq_ignore_ascii_case("r") => {
                self.reload_key(event);
            }
            Key::Character(c) if MAC && command && c.eq_ignore_ascii_case("m") => {
                if let Some(gfx) = &self.gfx {
                    gfx.window.set_minimized(true);
                }
            }
            // Ctrl+Shift+J: the JavaScript toggle.
            Key::Character(c)
                if command && self.modifiers.shift_key() && c.eq_ignore_ascii_case("j") =>
            {
                self.toggle_javascript();
            }
            Key::Named(NamedKey::F5) => self.reload_key(event),
            _ if zoom.is_some() => {
                if let Some((key, step)) = zoom {
                    self.zoom_key(event, &key, step);
                }
            }
            _ if history == Some(History::Back) => {
                self.page.go_back();
                self.sync_address();
            }
            _ if history == Some(History::Forward) => {
                self.page.go_forward();
                self.sync_address();
            }
            _ if self.toolbar.focused => self.handle_address_key(event),
            _ if self.toolbar.find_focused() => self.handle_find_key(event),
            _ => self.give_key(event, self.arrow_history(event)),
        }
    }

    /// The move in the history for Command with an arrow key on macOS. The page decides:
    /// in a text field the keys move the caret.
    fn arrow_history(&self, event: &KeyPress) -> Option<History> {
        match &event.logical_key {
            Key::Named(NamedKey::ArrowLeft) if MAC && self.command_key() => Some(History::Back),
            Key::Named(NamedKey::ArrowRight) if MAC && self.command_key() => Some(History::Forward),
            _ => None,
        }
    }

    /// The move in the history that a key asks for: Alt+Left and Alt+Right;
    /// on macOS Command with the keys right of P (`[` and `]` on a US
    /// keyboard, other letters elsewhere). See also [`App::arrow_history`].
    fn history_key(&self, event: &KeyPress) -> Option<History> {
        let key = &event.logical_key;
        if !MAC {
            return match key {
                Key::Named(NamedKey::ArrowLeft) if self.modifiers.alt_key() => Some(History::Back),
                Key::Named(NamedKey::ArrowRight) if self.modifiers.alt_key() => {
                    Some(History::Forward)
                }
                _ => None,
            };
        }
        if !self.command_key() {
            return None;
        }
        match event.physical_key {
            PhysicalKey::Code(KeyCode::BracketLeft) => Some(History::Back),
            PhysicalKey::Code(KeyCode::BracketRight) => Some(History::Forward),
            _ => None,
        }
    }

    /// The key and the zoom step that the key press asks for (ADR 0063
    /// section 2), if it is a zoom key: Ctrl with `=`, `+`, `-` or `0`, or
    /// the keypad's `+`, `-` and (Num Lock on) 0. macOS has commands with the
    /// Command key (`command.rs`) instead.
    fn zoom_key_of(&self, event: &KeyPress) -> Option<(swb_engine::Key, ZoomStep)> {
        if MAC {
            return None;
        }
        let key = engine_key_of(event)?;
        let step = swb_engine::zoom_key(&key, self.engine_modifiers())?;
        Some((key, step))
    }

    /// A zoom key. The page gets `keydown` first and zooms only if the page
    /// did not cancel it; a repeat of a held key does not zoom
    /// (`Page::browser_key_down`). While the address field has the focus the
    /// page gets nothing and the key zooms the page (Chromium's zoom keys
    /// work in its address bar; the page's view of it was not measured).
    fn zoom_key(&mut self, event: &KeyPress, key: &swb_engine::Key, step: ZoomStep) {
        let (key, repeat) = (key.clone(), event.repeat);
        if self.toolbar.has_focus() {
            if !repeat {
                self.page.tell(move |h| {
                    h.page.zoom_step(step);
                });
            }
        } else {
            let modifiers = self.key_modifiers(&key, true);
            self.page.tell(move |h| {
                h.page.browser_key_down(&key, modifiers, repeat);
            });
        }
        self.sync_address();
    }

    /// F5 or Ctrl+R: the page gets `keydown` first and the browser reloads
    /// only if the page did not handle it (Chromium; a script may keep the
    /// page). The address field has the focus: the page sees nothing. A
    /// repeat of the key does not reload again.
    fn reload_key(&mut self, event: &KeyPress) {
        let repeat = event.repeat;
        if !self.toolbar.focused
            && let Some(key) = engine_key_of(event)
        {
            let modifiers = self.key_modifiers(&key, true);
            self.page.tell(move |h| {
                if !h.page.key_down_repeating(&key, modifiers, repeat) && !repeat {
                    h.page.reload();
                }
            });
        } else if !repeat {
            self.page.reload();
        }
    }

    /// A key press while the address field has the focus.
    fn handle_address_key(&mut self, event: &KeyPress) {
        match &event.logical_key {
            Key::Named(NamedKey::Enter) => {
                self.navigate_to_input();
            }
            Key::Named(NamedKey::Escape) => {
                if !self.close_suggestions() {
                    self.toolbar.focused = false;
                    self.sync_address();
                }
            }
            Key::Named(NamedKey::ArrowDown) if self.step_suggestion(1) => {}
            Key::Named(NamedKey::ArrowUp) if self.step_suggestion(-1) => {}
            _ => self.handle_field_key(event),
        }
    }

    /// A key press that edits the field of the browser that has the focus.
    fn handle_field_key(&mut self, event: &KeyPress) {
        let ctrl = self.command_key();
        let shift = self.modifiers.shift_key();
        let alt = self.modifiers.alt_key();
        let Some(field) = self.toolbar.field() else {
            return;
        };
        if MAC && mac_field_key(field, &event.logical_key, ctrl, alt, shift) {
            return;
        }
        match &event.logical_key {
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
                if let Some(text) = self.paste()
                    && let Some(field) = self.toolbar.field()
                {
                    // The fields of the browser have one line.
                    let line = text.replace(['\n', '\r'], " ");
                    field.insert(line.trim());
                }
            }
            _ if !(ctrl || MAC && self.modifiers.control_key()) => {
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
        // New tabs follow the last choice.
        self.maker.parts.javascript = enabled;
        log::info!(
            "JavaScript {} for the next document",
            if enabled { "on" } else { "off" }
        );
    }
}

/// A move in the session history.
#[derive(Clone, Copy, Debug, PartialEq)]
enum History {
    Back,
    Forward,
}

impl History {
    fn take(self, page: &mut Page) {
        match self {
            History::Back => page.go_back(),
            History::Forward => page.go_forward(),
        };
    }
}

/// The editing keys of macOS in the address field: Option moves and deletes
/// by words, Command to the ends of the line, and so do the up and down
/// arrows. Returns false for other keys.
fn mac_field_key(field: &mut TextEdit, key: &Key, command: bool, alt: bool, shift: bool) -> bool {
    let Key::Named(key) = key else {
        return false;
    };
    match key {
        NamedKey::ArrowLeft if command => field.home(shift),
        NamedKey::ArrowRight if command => field.end(shift),
        NamedKey::ArrowLeft if alt => field.word_left(shift),
        NamedKey::ArrowRight if alt => field.word_right(shift),
        NamedKey::ArrowUp => field.home(shift),
        NamedKey::ArrowDown => field.end(shift),
        NamedKey::Backspace | NamedKey::Delete if command || alt => {
            if field.selection().is_empty() {
                match (key, command) {
                    (NamedKey::Backspace, true) => field.home(true),
                    (NamedKey::Backspace, false) => field.word_left(true),
                    (_, true) => field.end(true),
                    (_, false) => field.word_right(true),
                }
            }
            field.delete_selection();
        }
        _ => return false,
    }
    true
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
fn engine_key_of(event: &KeyPress) -> Option<swb_engine::Key> {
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
#[allow(clippy::unnecessary_wraps)] // The signature of the Linux version.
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
        #[cfg(target_os = "macos")]
        let attributes = mac::window_attributes(attributes);
        let window = match event_loop.create_window(attributes) {
            Ok(w) => Rc::new(w),
            Err(e) => {
                log::error!("cannot create window: {e}");
                event_loop.exit();
                return;
            }
        };
        let proxy = self.maker.proxy.clone();
        let wake = Arc::new(move || {
            // The event loop may already be gone at shutdown.
            let _ = proxy.send_event(UserEvent::Screen);
        });
        let screen = match Screen::new(&window, wake) {
            Ok(screen) => screen,
            Err(e) => {
                log::error!("cannot show frames: {e}");
                event_loop.exit();
                return;
            }
        };
        // Dead keys (an accent, then a letter) come as input method text on
        // macOS (`WindowEvent::Ime`).
        #[cfg(target_os = "macos")]
        window.set_ime_allowed(true);
        #[cfg(target_os = "macos")]
        swb_macos::take_title_bar(&*window);
        if BROWSER_UI {
            self.set_dark(window.theme() == Some(winit::window::Theme::Dark));
        }
        self.motion_is_logical = motion_is_logical(event_loop);
        self.gfx = Some(Gfx { screen, window });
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
        match event {
            // `about_to_wait` hears what a page on another thread says.
            UserEvent::Page(id) if id == self.tabs.slots.active_id() => self.page.wake(),
            UserEvent::Page(id) => {
                let mut parked = self.tabs.parked_mut();
                if let Some((_, page)) = parked.find(|(parked, _)| *parked == id) {
                    page.wake();
                }
            }
            UserEvent::Automation | UserEvent::Screen => {}
            UserEvent::Download(id, news) => self.downloads.note(id, news),
            #[cfg(target_os = "macos")]
            UserEvent::Menu(id) => self.run_menu(event_loop, id),
            #[cfg(target_os = "macos")]
            UserEvent::OpenUrl(url) => self.open_from_outside(&url),
            #[cfg(target_os = "macos")]
            UserEvent::Picked(request, pick) => self.picked(request, pick),
        }
        self.process_automation(event_loop);
        // The frame decision comes at the end of the batch (`about_to_wait`).
    }

    /// The browser ends: by the user's command, or with the session of macOS.
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.release_grab();
        self.close_profile();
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
        // The event loop of a page on this thread: the timers and other tasks that
        // are due.
        let pump_started = self.frame_log.enabled().then(Instant::now);
        let changed = self.page.turn();
        if let Some(started) = pump_started {
            self.frame_log.add_pump(started.elapsed());
        }
        self.end_composition();
        let parked = self.pump_parked();
        self.hear_pages();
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
        let save = self.sync_profile();
        let find = self.wait_for_find();
        self.sync_look();
        if self.quit {
            event_loop.exit();
            return;
        }
        self.sync_ime();
        self.place_candidates();
        let frame = self.next_frame_wanted();
        if frame {
            self.request_redraw();
        }
        // Wake up when the next task of a page on this thread is due (or a waiting
        // automation request times out); otherwise wait for input, the network or the
        // pages. A due time that the pump could not consume does not spin the loop.
        let deadline = earliest(self.page.next_turn(), parked);
        let deadline = earliest(deadline, save);
        // The fullscreen notice goes away on time: the loop wakes up then
        // (no timer thread, no busy loop).
        let deadline = earliest(deadline, self.notice_deadline());
        // After that time, a window that is not ready wakes the loop itself.
        let next_frame = self.next_frame.filter(|at| *at > Instant::now());
        let deadline = earliest(deadline, next_frame);
        let deadline = earliest(deadline, self.old_page_until);
        let scroll = self.scroll_due().filter(|at| *at > Instant::now());
        let deadline = earliest(deadline, scroll);
        let deadline = earliest(deadline, find);
        let deadline = wake_deadline(deadline, Instant::now(), changed || frame);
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
            // Another display can have another rate.
            WindowEvent::Moved(_) => self.follow_display(),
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
                    // The end of a gesture may go to another window.
                    self.page.wheel_gesture(false);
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
            WindowEvent::ThemeChanged(theme) if BROWSER_UI => {
                self.set_dark(theme == winit::window::Theme::Dark);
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
                self.handle_key(event_loop, &KeyPress::of(event));
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.frame_log.counts_mut().moves += 1;
                self.handle_cursor_moved(position);
            }
            WindowEvent::CursorLeft { .. } => {
                self.pointer_inside = false;
                self.toolbar.look.hover = None;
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
                if state == ElementState::Pressed {
                    self.finish_composition();
                }
                self.handle_mouse_button(button, state);
            }
            WindowEvent::MouseWheel { delta, phase, .. } => self.wheel(delta, phase),
            _ => {}
        }
        self.sync_page_focus();
        self.sync_pointer_lock();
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
}

/// True if the raw mouse motion is in logical units: Wayland and macOS.
fn motion_is_logical(event_loop: &ActiveEventLoop) -> bool {
    #[cfg(target_os = "linux")]
    let logical = winit::platform::wayland::ActiveEventLoopExtWayland::is_wayland(event_loop);
    #[cfg(not(target_os = "linux"))]
    let logical = {
        let _ = event_loop;
        cfg!(target_os = "macos")
    };
    logical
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
        let config = swb_engine::PageConfig {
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
    fn the_macos_keys_edit_the_address_by_words_and_to_its_ends() {
        let named = Key::Named;
        let mut field = TextEdit::new();
        field.set_text("one two three");
        field.end(false);
        assert!(mac_field_key(
            &mut field,
            &named(NamedKey::Backspace),
            false,
            true,
            false
        ));
        assert_eq!(field.text(), "one two ");
        assert!(mac_field_key(
            &mut field,
            &named(NamedKey::ArrowLeft),
            false,
            true,
            false
        ));
        assert_eq!(field.cursor(), 4);
        assert!(mac_field_key(
            &mut field,
            &named(NamedKey::Backspace),
            true,
            false,
            false
        ));
        assert_eq!(field.text(), "two ");
        assert!(mac_field_key(
            &mut field,
            &named(NamedKey::ArrowRight),
            true,
            false,
            true
        ));
        assert_eq!(field.selected_text(), "two ");
        // Plain keys stay with the common code.
        assert!(!mac_field_key(
            &mut field,
            &named(NamedKey::ArrowLeft),
            false,
            false,
            false
        ));
        assert!(!mac_field_key(
            &mut field,
            &Key::Character("a".into()),
            true,
            false,
            false
        ));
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
