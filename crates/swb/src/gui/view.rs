//! What the window has of a page (ADR 0191): a way to give it orders, and what the page
//! said about itself last. The names are those of [`Page`].
//!
//! The window never waits for a page. An order goes to the page, and the window goes on
//! with the state that it knows. Where the user must see the result of an order at once,
//! the window shows what the page will say ([`Expected`]) until it says something else.

use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Instant;

use swb_engine::{
    ChosenFile, CompositionStep, Cursor, DialogHandler, FontContext, LoadState, MediaCounters,
    Modifiers, MouseButton, NewWindow, Page, Point, Size, Url,
};

use super::clipboard::{SharedClipboard, SystemClipboardHandle};
use super::frame::{PageFrame, Target};
use super::host::{self, Host, Mailbox, Message, News, Order, Place};
use super::scroll::WindowScroll;
use super::tabs::{PageMaker, PageParts};
use super::toolbar::{ToolbarState, zoom_percent};
use super::window_to_page;

/// What a page is about to do about the pointer lock ([`super::lock::LockState`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct PointerLock {
    pub(super) pending: bool,
    pub(super) wanted: bool,
    pub(super) queued: bool,
}

/// What the window shows of a page or decides with.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools, reason = "independent facts")]
pub(super) struct PageState {
    title: String,
    url: Option<Url>,
    load_state: LoadState,
    loading: bool,
    /// The page shows an error in place of a document.
    failed: bool,
    can_go_back: bool,
    can_go_forward: bool,
    javascript: bool,
    javascript_available: bool,
    zoom: f64,
    shown_zoom: f64,
    hovered_link: Option<Url>,
    cursor: Cursor,
    fullscreen: bool,
    editable: bool,
    password: bool,
    composing: bool,
    lock: PointerLock,
}

impl Default for PageState {
    /// A new page.
    fn default() -> PageState {
        PageState {
            title: String::new(),
            url: None,
            load_state: LoadState::Idle,
            loading: false,
            failed: false,
            can_go_back: false,
            can_go_forward: false,
            javascript: false,
            javascript_available: true,
            zoom: 1.0,
            shown_zoom: 1.0,
            hovered_link: None,
            cursor: Cursor::Default,
            fullscreen: false,
            editable: false,
            password: false,
            composing: false,
            lock: PointerLock::default(),
        }
    }
}

/// Sets `slot`; true if that changes it.
fn put<T: PartialEq>(slot: &mut T, now: T) -> bool {
    let changed = *slot != now;
    *slot = now;
    changed
}

/// The same for a URL, which can be long: a copy only if it changed.
fn put_url(slot: &mut Option<Url>, now: Option<&Url>) -> bool {
    let changed = slot.as_ref() != now;
    if changed {
        *slot = now.cloned();
    }
    changed
}

impl PageState {
    pub(super) fn of(page: &mut Page) -> PageState {
        let mut state = PageState::default();
        state.follow(page);
        state
    }

    /// Makes this the state of `page`; true if that changes it.
    pub(super) fn follow(&mut self, page: &mut Page) -> bool {
        let mut changed = self.title != page.title();
        if changed {
            page.title().clone_into(&mut self.title);
        }
        changed |= put_url(&mut self.url, page.url());
        changed |= put_url(&mut self.hovered_link, page.hovered_link());
        changed |= put(&mut self.load_state, page.load_state());
        changed |= put(&mut self.loading, page.is_loading());
        changed |= put(&mut self.failed, page.error().is_some());
        changed |= put(&mut self.can_go_back, page.can_go_back());
        changed |= put(&mut self.can_go_forward, page.can_go_forward());
        changed |= put(&mut self.javascript, page.javascript());
        changed |= put(&mut self.javascript_available, page.javascript_available());
        changed |= put(&mut self.zoom, page.zoom());
        changed |= put(&mut self.shown_zoom, page.shown_zoom());
        changed |= put(&mut self.cursor, page.cursor());
        changed |= put(&mut self.fullscreen, page.is_fullscreen());
        changed |= put(&mut self.editable, page.has_editable_focus());
        changed |= put(&mut self.password, page.is_password_focused());
        changed |= put(&mut self.composing, page.is_composing());
        let lock = PointerLock {
            pending: page.pointer_lock_pending(),
            wanted: page.pointer_lock_wanted(),
            queued: page.pointer_lock_queued(),
        };
        changed | put(&mut self.lock, lock)
    }

    /// The toolbar's view of the state.
    pub(super) fn toolbar(&self) -> ToolbarState {
        ToolbarState {
            can_go_back: self.can_go_back,
            can_go_forward: self.can_go_forward,
            loading: self.loading,
            javascript: self.javascript,
            javascript_allowed: self.javascript_available,
            zoom_percent: zoom_percent(self.zoom),
        }
    }

    /// The text of the status bubble.
    pub(super) fn status(&self) -> Option<&str> {
        self.hovered_link.as_ref().map(Url::as_str)
    }
}

/// What the state of a page will be after an order.
#[derive(Clone, Debug)]
enum Expected {
    Loads(Url),
    LoadsAgain,
    Stops,
    LeavesFullscreen,
    LosesPointer,
    /// The answer to a request for the pointer is under way.
    HasAnswer,
    JavaScript(bool),
}

impl Expected {
    fn show(&self, state: &mut PageState) {
        match self {
            Expected::Loads(url) => {
                state.url = Some(url.clone());
                state.loading = true;
                state.load_state = LoadState::LoadingDocument;
            }
            Expected::LoadsAgain => {
                state.loading = true;
                state.load_state = LoadState::LoadingDocument;
            }
            Expected::Stops => state.loading = false,
            Expected::LeavesFullscreen => state.fullscreen = false,
            Expected::LosesPointer => state.lock = PointerLock::default(),
            Expected::HasAnswer => {
                state.lock.pending = false;
                state.lock.queued = true;
            }
            Expected::JavaScript(on) => state.javascript = *on,
        }
    }
}

/// How the orders get to the page.
enum Link {
    /// The page has a thread, which gets them here.
    Thread(Sender<Message>),
    /// The page is on the thread of the window and carries them out at once.
    Inline(Box<Host>),
    /// The thread ended with a panic.
    Gone,
}

/// What a new page needs.
struct Start {
    parts: PageParts,
    /// The name of the thread of the page, if it gets one.
    thread: Option<String>,
    /// Shows the dialogs of the scripts, on the thread of the window.
    dialogs: Option<DialogHandler>,
    clipboard: SharedClipboard,
}

impl Start {
    fn link(self, mailbox: &Arc<Mailbox>, wake: impl Fn() + Send + Sync + 'static) -> Link {
        if let Some(name) = self.thread {
            let (orders, inbox) = mpsc::channel();
            let (parts, waker) = (self.parts.clone(), orders.clone());
            let its_mailbox = Arc::clone(mailbox);
            let asks = self.dialogs.is_some();
            let started = thread::Builder::new()
                .name(name)
                .stack_size(crate::stack::PAGE_STACK)
                .spawn(move || {
                    let ended = Arc::clone(&its_mailbox);
                    let make = move || {
                        let dialogs = asks.then(|| host::dialogs_through(&its_mailbox));
                        let clipboard = host::ClipboardThrough(Arc::clone(&its_mailbox));
                        let notify = move || {
                            // The page can be gone.
                            let _ = waker.send(Message::Wake);
                        };
                        let page = parts.make(notify, dialogs, Box::new(clipboard));
                        Host::new(page, its_mailbox, true)
                    };
                    let run = std::panic::AssertUnwindSafe(move || host::run(make, &inbox));
                    // The panic said what it is about; the other pages go on.
                    if std::panic::catch_unwind(run).is_err() {
                        ended.say_gone();
                    }
                });
            match started {
                Ok(_) => return Link::Thread(orders),
                Err(e) => log::warn!("a page runs on the thread of the window: {e}"),
            }
        }
        let mut parts = self.parts;
        parts.scripts_allowed &= crate::stack::main_stack_is_enough();
        let clipboard = SystemClipboardHandle(self.clipboard);
        let page = parts.make(wake, self.dialogs, Box::new(clipboard));
        Link::Inline(Box::new(Host::new(page, Arc::clone(mailbox), false)))
    }
}

/// A page, as the window has it.
pub(super) struct View {
    link: Link,
    mailbox: Arc<Mailbox>,
    /// What the page said.
    said: PageState,
    /// The same with what the window expects.
    state: PageState,
    expected: Vec<(u64, Expected)>,
    /// The number of the last order, and of the last one that the page carried out.
    sent: u64,
    seen: u64,
    /// The number of the last step of an input method.
    composed: u64,
    news: Vec<News>,
    frames: Vec<PageFrame>,
    /// The page has the wish for a frame.
    asked: bool,
    /// The run of the frames that the window takes.
    run: u32,
    scroll: WindowScroll,
    media: MediaCounters,
    /// What the page was told last, so that it hears only of changes.
    window_hidden: Option<bool>,
    frame_rate: Option<f64>,
    pointer_inside: bool,
    /// The user does not see the page: another tab is active.
    parked: bool,
    /// The thread of the page ended, and the window does not know it yet.
    ended: bool,
}

impl View {
    /// A page for the tab `id`: on a thread of its own if `maker` says so and the system
    /// has one.
    pub(super) fn new(maker: &PageMaker, id: u32) -> View {
        let start = Start {
            parts: maker.parts.clone(),
            thread: maker.threads.then(|| format!("page {id}")),
            dialogs: maker.dialogs.clone(),
            clipboard: maker.clipboard.clone(),
        };
        View::start(start, maker.waker(id))
    }

    /// `wake` tells the window that the page has something.
    fn start(start: Start, wake: impl Fn() + Clone + Send + Sync + 'static) -> View {
        let said = PageState {
            javascript: start.parts.javascript && start.parts.scripts_allowed,
            javascript_available: start.parts.scripts_allowed,
            ..PageState::default()
        };
        let mailbox = Mailbox::new(wake.clone());
        let link = start.link(&mailbox, wake);
        let mut view = View {
            link,
            mailbox,
            state: said.clone(),
            said,
            expected: Vec::new(),
            sent: 0,
            seen: 0,
            composed: 0,
            news: Vec::new(),
            frames: Vec::new(),
            asked: false,
            run: 0,
            scroll: WindowScroll::default(),
            media: MediaCounters::default(),
            window_hidden: None,
            frame_rate: None,
            pointer_inside: false,
            parked: false,
            ended: false,
        };
        view.after_order();
        view
    }

    // ----- What the page said -----

    pub(super) fn state(&self) -> &PageState {
        &self.state
    }

    pub(super) fn url(&self) -> Option<&Url> {
        self.state.url.as_ref()
    }

    pub(super) fn title(&self) -> &str {
        &self.state.title
    }

    pub(super) fn load_state(&self) -> LoadState {
        self.state.load_state
    }

    pub(super) fn is_loading(&self) -> bool {
        self.state.loading
    }

    /// True if the page shows an error in place of a document.
    pub(super) fn has_failed(&self) -> bool {
        self.state.failed
    }

    /// True for a page that has nothing yet: a new tab.
    pub(super) fn is_empty(&self) -> bool {
        self.state.url.is_none() && !self.state.loading
    }

    #[cfg(target_os = "macos")]
    pub(super) fn can_go_back(&self) -> bool {
        self.state.can_go_back
    }

    #[cfg(target_os = "macos")]
    pub(super) fn can_go_forward(&self) -> bool {
        self.state.can_go_forward
    }

    pub(super) fn javascript(&self) -> bool {
        self.state.javascript
    }

    pub(super) fn javascript_available(&self) -> bool {
        self.state.javascript_available
    }

    pub(super) fn zoom(&self) -> f64 {
        self.state.zoom
    }

    pub(super) fn shown_zoom(&self) -> f64 {
        self.state.shown_zoom
    }

    pub(super) fn cursor(&self) -> Cursor {
        self.state.cursor
    }

    pub(super) fn is_fullscreen(&self) -> bool {
        self.state.fullscreen
    }

    pub(super) fn has_editable_focus(&self) -> bool {
        self.state.editable
    }

    pub(super) fn is_password_focused(&self) -> bool {
        self.state.password
    }

    /// True if the page shows the text that an input method composes, or has yet to get
    /// the last step of it.
    pub(super) fn is_composing(&self) -> bool {
        self.state.composing || !self.has_done(self.composed)
    }

    /// False if the page has no focus in editable content now. The order of the click that
    /// gives it to one may be on its way.
    pub(super) fn may_have_editable_focus(&self) -> bool {
        self.state.editable || !self.has_done(self.sent)
    }

    pub(super) fn pointer_lock(&self) -> PointerLock {
        self.state.lock
    }

    pub(super) fn media_counters(&self) -> MediaCounters {
        match &self.link {
            Link::Inline(host) => host.page.media_counters(),
            _ => self.media,
        }
    }

    /// True if the page carried out the order with this number, and the state and the
    /// news say so.
    fn has_done(&self, order: u64) -> bool {
        self.seen >= order || matches!(self.link, Link::Gone)
    }

    // ----- Orders -----

    fn give(&mut self, order: Order) {
        self.sent += 1;
        match &mut self.link {
            // A thread that ended says so itself (`Posted::gone`).
            Link::Thread(orders) => {
                let _ = orders.send(Message::Order(self.sent, order));
            }
            Link::Inline(host) => {
                host.obey(self.sent, order);
                self.after_order();
            }
            Link::Gone => {}
        }
    }

    /// A page on the thread of the window has its new state at once.
    fn after_order(&mut self) {
        if let Link::Inline(host) = &mut self.link {
            host.publish(false);
            self.look();
        }
    }

    /// Runs `order` where the page is.
    pub(super) fn tell(&mut self, order: impl FnOnce(&mut Host) + Send + 'static) {
        self.give(Order::Run(Box::new(order)));
    }

    /// The same, and the window shows what it expects until the page has done it.
    fn tell_expecting(
        &mut self,
        expected: Expected,
        order: impl FnOnce(&mut Host) + Send + 'static,
    ) {
        self.tell(move |h| {
            order(h);
            h.answer();
        });
        if !self.has_done(self.sent) {
            expected.show(&mut self.state);
            self.expected.push((self.sent, expected));
        }
    }

    pub(super) fn navigate(&mut self, url: Url) {
        let expected = Expected::Loads(url.clone());
        self.tell_expecting(expected, move |h| h.page.navigate(url));
    }

    /// See [`Page::show_ended`].
    pub(super) fn show_ended(&mut self, url: Url) {
        self.tell(move |h| h.page.show_ended(url));
    }

    pub(super) fn load_new_window(&mut self, window: NewWindow) {
        let expected = Expected::Loads(window.url().clone());
        self.tell_expecting(expected, move |h| h.page.load_new_window(window));
    }

    pub(super) fn reload(&mut self) {
        self.tell_expecting(Expected::LoadsAgain, |h| h.page.reload());
    }

    pub(super) fn stop(&mut self) {
        self.tell_expecting(Expected::Stops, |h| h.page.stop());
    }

    pub(super) fn go_back(&mut self) {
        self.tell(|h| {
            h.page.go_back();
        });
    }

    pub(super) fn go_forward(&mut self) {
        self.tell(|h| {
            h.page.go_forward();
        });
    }

    pub(super) fn exit_fullscreen_fully(&mut self) {
        self.tell_expecting(Expected::LeavesFullscreen, |h| {
            h.page.exit_fullscreen_fully();
        });
    }

    pub(super) fn end_pointer_lock(&mut self, by_user: bool) {
        self.tell_expecting(Expected::LosesPointer, move |h| {
            h.page.end_pointer_lock(by_user);
        });
    }

    pub(super) fn pointer_lock_answer(&mut self, granted: bool) {
        self.tell_expecting(Expected::HasAnswer, move |h| {
            h.page.pointer_lock_answer(granted);
        });
    }

    pub(super) fn set_javascript(&mut self, on: bool) {
        self.tell_expecting(Expected::JavaScript(on), move |h| h.page.set_javascript(on));
    }

    pub(super) fn set_color_scheme(&mut self, dark: bool) {
        self.tell(move |h| h.page.set_color_scheme(dark));
    }

    /// The page area has this size (in CSS px at zoom 1) and scale, and the window takes
    /// frames for `target`.
    pub(super) fn set_viewport(&mut self, size: Size, scale: f32, target: Option<Target>) {
        self.give(Order::Viewport {
            size,
            scale,
            target,
        });
    }

    pub(super) fn set_window_hidden(&mut self, hidden: bool) {
        if self.window_hidden.replace(hidden) != Some(hidden) {
            self.tell(move |h| h.page.set_window_hidden(hidden));
        }
    }

    pub(super) fn set_window_focus(&mut self, focused: bool) {
        self.tell(move |h| h.page.set_window_focus(focused));
    }

    pub(super) fn set_frame_rate(&mut self, rate: f64) {
        if self.frame_rate.replace(rate) != Some(rate) {
            self.tell(move |h| h.page.set_frame_rate(rate));
        }
    }

    pub(super) fn mouse_move(&mut self, place: Place) {
        self.pointer_inside = true;
        self.give(Order::Move(place));
    }

    pub(super) fn mouse_leave(&mut self) {
        if std::mem::take(&mut self.pointer_inside) {
            self.tell(|h| {
                h.page.mouse_leave();
            });
        }
    }

    pub(super) fn mouse_down(
        &mut self,
        place: Place,
        button: MouseButton,
        modifiers: Modifiers,
        count: u32,
    ) {
        self.pointer_inside = true;
        self.tell(move |h| {
            let (x, y) = place.on(&h.page);
            h.page.mouse_down(x, y, button, modifiers, count);
        });
    }

    pub(super) fn mouse_up(&mut self, place: Place, button: MouseButton) {
        self.tell(move |h| {
            let (x, y) = place.on(&h.page);
            h.page.mouse_up(x, y, button);
        });
    }

    pub(super) fn pointer_motion(&mut self, dx: f32, dy: f32) {
        self.give(Order::Motion(dx, dy));
    }

    /// The wheel turned at `place`; without one the page itself scrolls. `notches`: see
    /// [`Order::Wheel`].
    pub(super) fn wheel(&mut self, place: Option<Place>, by: (f32, f32), notches: bool) {
        let zoom = self.state.shown_zoom as f32;
        let point = place.map(|p| {
            let (x, y) = window_to_page(p.position, p.rows, p.scale * zoom);
            Point::new(x, y.max(0.0))
        });
        let moved = self.scroll.turn(self.sent + 1, point, by, notches);
        self.give(Order::Wheel {
            place,
            by,
            notches,
            moved: moved.map(|by| self.scroll.moved_by(by)),
        });
    }

    /// Moves the page on its way after a notch of the wheel ([`WindowScroll::step`]).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "macOS only"))]
    pub(super) fn step_wheel(&mut self) {
        if let Some(moved) = self.scroll.step(self.sent + 1) {
            self.give(Order::Wheel {
                place: None,
                by: (0.0, 0.0),
                notches: true,
                moved: Some(self.scroll.moved_by(moved)),
            });
        }
    }

    /// How far the window has scrolled the page.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "macOS only"))]
    pub(super) fn window_scroll(&self) -> &WindowScroll {
        &self.scroll
    }

    /// The files that the user chose; `None` if they canceled the panel.
    pub(super) fn give_files(&mut self, files: Option<Vec<ChosenFile>>) {
        self.tell(move |h| {
            if !h.page.give_files(files) {
                h.say(News::FilesTooLarge);
            }
        });
    }

    pub(super) fn wheel_gesture(&mut self, running: bool) {
        self.scroll.gesture(running);
        self.tell(move |h| h.page.wheel_gesture(running));
    }

    /// A step of the text that an input method composes, if it writes in the page.
    pub(super) fn compose(&mut self, step: CompositionStep) {
        self.tell(move |h| {
            if h.page.has_editable_focus() || step == CompositionStep::Cancel {
                h.page.compose(&step);
            }
            h.answer();
        });
        self.composed = self.sent;
    }

    // ----- Tabs -----

    /// Another tab is active from now on.
    pub(super) fn park(&mut self) {
        self.parked = true;
        self.forget_told();
        self.tell(Host::hide);
    }

    /// The tab is active again.
    pub(super) fn unpark(&mut self) {
        self.parked = false;
        self.forget_told();
        self.tell(Host::show);
    }

    fn forget_told(&mut self) {
        self.window_hidden = None;
        self.frame_rate = None;
        self.forget_frames();
    }

    // ----- The event loop of the window -----

    /// A page on the thread of the window hears from the network.
    pub(super) fn wake(&mut self) {
        if let Link::Inline(host) = &mut self.link {
            host.wake();
        }
    }

    /// A turn of the event loop of a page on the thread of the window. Returns true if
    /// something changed.
    pub(super) fn turn(&mut self) -> bool {
        let Link::Inline(host) = &mut self.link else {
            return false;
        };
        let changed = host.turn();
        host.publish(true);
        changed
    }

    /// When that is due again.
    pub(super) fn next_turn(&self) -> Option<Instant> {
        match &self.link {
            Link::Inline(host) => host.next_turn(),
            _ => None,
        }
    }

    /// Looks at what the page left. Its news wait for [`View::take_news`].
    pub(super) fn look(&mut self) {
        let posted = self.mailbox.take();
        self.news.extend(posted.news);
        // Nobody shows the frame of a page behind another.
        if !self.parked {
            for frame in posted.frames {
                if frame.run == self.run {
                    self.scroll.take(&frame);
                    self.frames.push(frame);
                }
            }
        }
        self.media = posted.media.unwrap_or(self.media);
        if posted.gone {
            self.link = Link::Gone;
            self.ended = true;
        }
        let seen = self.seen.max(posted.seen);
        let state = posted.state;
        if state.is_some() || seen != self.seen && !self.expected.is_empty() {
            if let Some(state) = state {
                self.said = *state;
            }
            self.expected.retain(|(order, _)| *order > seen);
            self.state.clone_from(&self.said);
            for (_, expected) in &self.expected {
                expected.show(&mut self.state);
            }
        }
        self.seen = seen;
    }

    /// Takes what the page left: its news, and true if its thread ended with a panic.
    pub(super) fn take_news(&mut self) -> (Vec<News>, bool) {
        self.look();
        (
            std::mem::take(&mut self.news),
            std::mem::take(&mut self.ended),
        )
    }

    // ----- Frames -----

    /// Asks for the next frame, one of the run `run`. The page makes it when something
    /// changed.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "macOS only"))]
    pub(super) fn ask_frame(&mut self, run: u32, target: Target) {
        if self.asked || self.parked {
            return;
        }
        self.asked = true;
        self.run = run;
        self.tell(move |h| h.ask_frame(run, target));
        if let Link::Inline(host) = &mut self.link {
            host.publish(true);
            self.look();
        }
    }

    /// The frames of the run `run` that arrived, in order.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "macOS only"))]
    pub(super) fn take_frames(&mut self, run: u32) -> Vec<PageFrame> {
        self.asked &= !self.has_frames();
        let mut frames = std::mem::take(&mut self.frames);
        frames.retain(|frame| frame.run == run);
        frames
    }

    /// What the page drew ahead of the last frame that the window took, if no other
    /// frame waits ([`View::take_frames`] gives them then).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "macOS only"))]
    pub(super) fn take_ahead(&mut self, run: u32) -> Vec<PageFrame> {
        if self.has_frames() || run != self.run {
            return Vec::new();
        }
        std::mem::take(&mut self.frames)
    }

    /// True if a frame with something new to show waits.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "macOS only"))]
    pub(super) fn has_frames(&self) -> bool {
        self.frames.iter().any(|frame| !frame.ahead)
    }

    /// The wish for a frame of an old run is void.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "macOS only"))]
    pub(super) fn forget_frames(&mut self) {
        self.frames.clear();
        self.scroll.forget();
        self.asked = false;
    }

    /// The page, if it is on the thread of the window.
    pub(super) fn page(&mut self) -> Option<&mut Page> {
        match &mut self.link {
            Link::Inline(host) => Some(&mut host.page),
            _ => None,
        }
    }

    /// True if the page is on the thread of the window and has something new to draw.
    #[cfg_attr(target_os = "macos", allow(dead_code, reason = "not for macOS"))]
    pub(super) fn frame_outdated(&self) -> bool {
        matches!(&self.link, Link::Inline(host) if host.page.frame_outdated())
    }
}

impl Drop for View {
    fn drop(&mut self) {
        // A page that waits for the window goes on, and then its thread ends.
        self.mailbox.close();
        if let Link::Thread(orders) = &self.link {
            let _ = orders.send(Message::End);
        }
    }
}

/// The fonts of the toolbar and of what else the browser draws: those of the page if it
/// is on the thread of the window, else its own.
pub(super) struct UiFonts {
    make: fn() -> FontContext,
    own: Option<Box<FontContext>>,
}

impl UiFonts {
    pub(super) fn new(make: fn() -> FontContext) -> UiFonts {
        UiFonts { make, own: None }
    }

    pub(super) fn with<'a>(&'a mut self, page: &'a mut View) -> &'a mut FontContext {
        match page.page() {
            Some(page) => page.fonts(),
            None => self.own.get_or_insert_with(|| Box::new((self.make)())),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use swb_engine::{ClockMode, DialogAnswer, PageClock};

    use super::*;

    const SECONDS: Duration = Duration::from_secs(20);

    fn parts() -> PageParts {
        PageParts {
            fetcher: Arc::new(swb_net::NetworkFetcher::new()),
            fonts: FontContext::for_tests,
            scripts_allowed: true,
            javascript: true,
            animations: true,
            dark: false,
            clock: PageClock::new(ClockMode::Real, None).seed(),
            #[cfg(feature = "media")]
            audio: None,
            local_storage: swb_engine::SharedStorage::default(),
            broadcasts: swb_engine::BroadcastGroup::default(),
            windows: swb_engine::WindowGroup::default(),
            databases: swb_engine::databases_in_memory(),
            zooms: swb_engine::ZoomHosts::default(),
        }
    }

    fn view(parts: PageParts, thread: bool) -> View {
        let start = Start {
            parts,
            thread: thread.then(|| "page of a test".to_owned()),
            dialogs: Some(std::rc::Rc::new(|_| DialogAnswer::default())),
            clipboard: SharedClipboard::default(),
        };
        let mut view = View::start(start, || {});
        view.set_viewport(Size::new(400.0, 300.0), 1.0, None);
        view
    }

    fn page(html: &str) -> Url {
        Url::parse(&format!("data:text/html,{html}")).expect("a URL")
    }

    /// Runs the loop of the window until `test` holds; the news go to `news`.
    fn until(view: &mut View, news: &mut Vec<News>, test: impl Fn(&View, &[News]) -> bool) {
        let start = Instant::now();
        loop {
            view.wake();
            view.turn();
            news.extend(view.take_news().0);
            if test(view, news) {
                return;
            }
            assert!(start.elapsed() < SECONDS, "{:?}", view.state());
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn until_title(view: &mut View, title: &str) {
        until(view, &mut Vec::new(), |view, _| view.title() == title);
    }

    #[test]
    fn a_page_says_the_same_on_each_thread() {
        let state = |thread| {
            let mut view = view(parts(), thread);
            view.navigate(page(
                "<title>one</title><input id=i><script>i.focus();onkeydown=()=>document.title='two'</script>",
            ));
            assert!(view.is_loading(), "the window shows it at once");
            until(&mut view, &mut Vec::new(), |view, _| {
                !view.is_loading() && view.title() == "one" && view.has_editable_focus()
            });
            view.tell(|h| {
                h.page
                    .key_down(&swb_engine::Key::Enter, Modifiers::default());
            });
            until_title(&mut view, "two");
            assert_eq!(view.page().is_some(), !thread);
            view.state().clone()
        };
        // Scripts need the large stack.
        let inline = crate::stack::on_page_thread(|| state(false)).expect("a thread");
        assert_eq!(inline, state(true));
    }

    #[test]
    fn a_window_does_not_wait_for_a_busy_page() {
        let mut view = view(parts(), true);
        view.navigate(page("<title>one</title>"));
        until_title(&mut view, "one");
        until(&mut view, &mut Vec::new(), |view, _| !view.is_loading());

        let block = |view: &mut View| {
            let (go_on, waits) = mpsc::channel::<()>();
            view.tell(move |_| {
                let _ = waits.recv_timeout(SECONDS);
            });
            go_on
        };
        let go_on = block(&mut view);
        let next = page("<title>two</title>");
        view.navigate(next.clone());
        view.set_javascript(false);
        view.look();
        assert_eq!(view.url(), Some(&next));
        assert!(view.is_loading() && !view.javascript());
        assert_eq!(view.title(), "one", "the page did nothing yet");
        go_on.send(()).expect("the page waits");
        until_title(&mut view, "two");
        until(&mut view, &mut Vec::new(), |view, _| !view.is_loading());
        assert!(!view.javascript());

        let go_on = block(&mut view);
        view.reload();
        assert!(view.is_loading());
        view.stop();
        assert!(!view.is_loading());
        go_on.send(()).expect("the page waits");
        until(&mut view, &mut Vec::new(), |view, _| {
            view.expected.is_empty()
        });
        assert!(!view.is_loading());
    }

    #[test]
    fn a_busy_page_scrolls_in_the_window() {
        let mut view = view(parts(), true);
        view.navigate(page("<title>one</title><div style='height:3000px'></div>"));
        until_title(&mut view, "one");
        until(&mut view, &mut Vec::new(), |view, _| !view.is_loading());
        let target = Target {
            size: (400, 300),
            layered: true,
            max_side: 8192,
        };
        // A frame, and what the page draws ahead of it.
        view.ask_frame(1, target);
        until(&mut view, &mut Vec::new(), |view, _| {
            view.frames.iter().any(|frame| frame.ahead)
        });
        let first = view.take_frames(1);
        assert!(!first[0].ahead && first[1].ahead, "{}", first.len());

        let (go_on, waits) = mpsc::channel::<()>();
        view.tell(move |_| {
            let _ = waits.recv_timeout(SECONDS);
        });
        let place = Place {
            position: winit::dpi::PhysicalPosition::new(20.0, 200.0),
            rows: 40.0,
            scale: 1.0,
        };
        for _ in 0..3 {
            view.wheel(Some(place), (0.0, 25.0), false);
        }
        let there = Some(Point::new(0.0, 75.0));
        assert_eq!(view.window_scroll().offset(), there);
        assert!(!view.has_frames(), "the page is busy");
        view.ask_frame(1, target);
        go_on.send(()).expect("the page waits");
        until(&mut view, &mut Vec::new(), |view, _| {
            let last = view.frames.last();
            last.is_some_and(|frame| frame.seen == view.sent)
        });
        let frames = view.take_frames(1);
        let last = frames.last().and_then(|frame| frame.moving.as_deref());
        assert_eq!(last.map(swb_engine::MovingPage::scroll), there);
        assert_eq!(view.window_scroll().offset(), there);
    }

    #[test]
    fn the_thread_of_a_closed_tab_ends() {
        let parts = parts();
        let fetcher = Arc::clone(&parts.fetcher);
        let mut news = Vec::new();
        let mut view = view(parts, true);
        // A script waits for the answer of the user, who closes the tab.
        view.navigate(page(
            "<title>one</title><script>setTimeout(()=>alert(1))</script>",
        ));
        until(&mut view, &mut news, |_, news| {
            news.iter().any(|news| matches!(news, News::Dialog(..)))
        });
        drop((view, news));
        let start = Instant::now();
        while Arc::strong_count(&fetcher) > 1 {
            assert!(start.elapsed() < SECONDS, "the page is still there");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_page_that_panics_is_gone_and_the_window_goes_on() {
        let mut view = view(parts(), true);
        view.navigate(page("<title>one</title>"));
        until_title(&mut view, "one");
        view.tell(|_| panic!("the panic of a test"));
        let start = Instant::now();
        // Another look at the page does not hide its end.
        view.look();
        while !view.take_news().1 {
            assert!(start.elapsed() < SECONDS);
            thread::sleep(Duration::from_millis(1));
        }
        assert!(!view.take_news().1, "said once");
        view.stop();
        view.reload();
        assert_eq!(view.title(), "one");
    }

    #[test]
    fn a_page_draws_when_the_window_takes_a_frame() {
        let target = Target {
            size: (400, 300),
            layered: false,
            max_side: 4096,
        };
        for thread in [false, true] {
            let mut view = view(parts(), thread);
            let count = Arc::new(AtomicUsize::new(0));
            let frame = |view: &mut View, run: u32| {
                view.ask_frame(run, target);
                until(view, &mut Vec::new(), |view, _| view.has_frames());
                count.fetch_add(1, Ordering::Relaxed);
                view.take_frames(run)
            };
            view.navigate(page("<body style='background:red'>"));
            until(&mut view, &mut Vec::new(), |view, _| !view.is_loading());
            let first = frame(&mut view, 1);
            assert_eq!(first.len(), 1);
            assert!(first.iter().all(|frame| frame.size == (400, 300)));

            // Nothing changed: no frame, also after a while.
            view.ask_frame(1, target);
            for _ in 0..30 {
                view.turn();
                view.look();
                thread::sleep(Duration::from_millis(1));
            }
            assert!(!view.has_frames());
            // A change brings the frame that the window waits for.
            view.navigate(page("<body style='background:blue'>"));
            until(&mut view, &mut Vec::new(), |view, _| view.has_frames());
            assert!(view.take_frames(2).is_empty(), "a frame of another run");
            // A new run starts with all of the page.
            view.forget_frames();
            let again = frame(&mut view, 2);
            assert!(again.iter().any(|frame| !frame.changes.is_empty()));
            // A page behind another one draws nothing.
            view.park();
            view.ask_frame(2, target);
            view.turn();
            view.look();
            assert!(!view.has_frames());
            view.unpark();
            assert_eq!(frame(&mut view, 3).len(), 1);
        }
    }
}
