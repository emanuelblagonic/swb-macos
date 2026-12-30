//! A page and what runs around it, on the thread of the page (ADR 0191): the orders
//! of the window, the event loop, the frames, and what the page says to the window.
//!
//! On macOS a page has a thread of its own, and [`run`] is its loop. On other systems
//! the window calls the same [`Host`] on its own thread ([`super::view::View`] knows
//! which). The window never waits for a page; a page may wait for the window, which
//! answers dialogs and gives the clipboard.
//!
//! The page of a tab behind the active one goes on loading and runs its timers at most
//! once a second, as in other browsers, but it paints nothing.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use swb_automation::{PageRequests, WindowRequest};
use swb_engine::{
    ChoiceRequest, ClipboardContents, Dialog, DialogAnswer, DialogHandler, DialogKind, Download,
    FileRequest, Found, Key, MediaCounters, Modifiers, NewWindow, Page, Picked, PickerRequest,
    Pixmap, Size, SystemClipboard, Url,
};
use swb_layout::Rect;
use winit::dpi::PhysicalPosition;
use winit::keyboard::{Key as WindowKey, NamedKey};

use super::frame::{PageFrame, Painter, Target};
use super::view::PageState;
use super::{KeyPress, MAC, earliest, engine_key_of, typed_key, wake_deadline, window_to_page};

/// How often the timers of a page behind another run.
const HIDDEN_TURN: Duration = Duration::from_secs(1);
/// The same while it plays sound: its next data must arrive in time.
const HIDDEN_MEDIA_TURN: Duration = Duration::from_millis(100);
/// How often such a page runs for messages and the network between two turns of its
/// timers: two pages can answer each other without end.
const HIDDEN_ROUNDS: u32 = 50;
/// A page draws ahead only if it has nothing to do for this time: about what a row of
/// tiles takes.
const ROOM_AHEAD: Duration = Duration::from_millis(5);
/// The most bytes of the text of a dialog that go to the window, which shows less.
const MAX_DIALOG_TEXT: usize = 64 * 1024;

/// What a page says to the window.
pub(super) enum News {
    /// The page opens windows.
    Windows(Vec<NewWindow>),
    /// The page saves files. `empty`: it shows nothing itself.
    Downloads {
        files: Vec<Download>,
        empty: bool,
    },
    /// The user chooses files for the page.
    Files(FileRequest),
    /// The page has no room for the files that the user chose.
    FilesTooLarge,
    /// The user opened a select.
    Choice(ChoiceRequest),
    /// The panel for a date or a color; `None` closes the one that is open. Only macOS has these
    /// panels: elsewhere the page never asks.
    #[cfg_attr(not(target_os = "macos"), expect(dead_code))]
    Picker(Option<PickerRequest>),
    /// A script closed the window of the page.
    Close,
    /// A script asked for the page to come to the front.
    Focus,
    /// A script asks the user; the page waits for the answer.
    Dialog(Question, Sender<DialogAnswer>),
    /// The page waits for the content of the clipboard.
    ReadClipboard(Sender<ClipboardContents>),
    WriteClipboard(ClipboardContents),
    /// The user selected this text (for the primary selection of Linux).
    Selected(String),
    /// The page left the command "find" to the browser: its selection. `None`: it took
    /// the key.
    Find(Option<String>),
    /// The result of a search for `text`.
    Found {
        text: String,
        found: Found,
    },
    /// The context menu for the press of the secondary button.
    ContextMenu(Box<ContextMenu>),
    /// Where the caret is, in the viewport of the page.
    Caret(Option<Rect>),
    /// The page for a picture of the window that a client asked for.
    Screenshot {
        request: WindowRequest,
        page: Option<Pixmap>,
        state: Box<PageState>,
    },
}

/// What a context menu is for.
#[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "macOS shows it"))]
pub(super) struct ContextMenu {
    /// Where the press was, in CSS px of the window.
    pub(super) at: (f32, f32),
    pub(super) link: Option<Url>,
    /// The link as a new tab, if the page may open it.
    pub(super) window: Option<NewWindow>,
    pub(super) selection: String,
    pub(super) editing: bool,
}

/// A [`Dialog`] on its way to the window.
pub(super) struct Question {
    kind: QuestionKind,
    message: String,
    origin: Option<String>,
    may_block: bool,
}

enum QuestionKind {
    Alert,
    Confirm,
    Prompt(String),
}

impl Question {
    fn of(dialog: &Dialog<'_>) -> Question {
        let cut = |text: &str| {
            let end = text.floor_char_boundary(MAX_DIALOG_TEXT);
            text.get(..end).unwrap_or_default().to_owned()
        };
        Question {
            kind: match dialog.kind {
                DialogKind::Alert => QuestionKind::Alert,
                DialogKind::Confirm => QuestionKind::Confirm,
                DialogKind::Prompt { default } => QuestionKind::Prompt(cut(default)),
            },
            message: cut(dialog.message),
            origin: dialog.origin.map(str::to_owned),
            may_block: dialog.may_block,
        }
    }

    /// Lets `handler` ask the user.
    pub(super) fn ask(&self, handler: &DialogHandler) -> DialogAnswer {
        handler(&Dialog {
            kind: match &self.kind {
                QuestionKind::Alert => DialogKind::Alert,
                QuestionKind::Confirm => DialogKind::Confirm,
                QuestionKind::Prompt(default) => DialogKind::Prompt { default },
            },
            message: &self.message,
            origin: self.origin.as_deref(),
            may_block: self.may_block,
        })
    }
}

/// What a page left for the window since the last look.
#[derive(Default)]
pub(super) struct Posted {
    /// The state of the page, if it changed.
    pub(super) state: Option<Box<PageState>>,
    /// The number of the last order that the page has carried out.
    pub(super) seen: u64,
    pub(super) news: Vec<News>,
    pub(super) frames: Vec<PageFrame>,
    /// The counters of the videos, for the frame log.
    pub(super) media: Option<MediaCounters>,
    /// The thread of the page ended with a panic.
    pub(super) gone: bool,
    /// The window knows that something is here.
    called: bool,
    /// The window is done with the page.
    closed: bool,
}

/// Where a page leaves its news, its state and its frames for the window.
pub(super) struct Mailbox {
    posted: Mutex<Posted>,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Mailbox {
    /// `wake` tells the window that something is here.
    pub(super) fn new(wake: impl Fn() + Send + Sync + 'static) -> Arc<Mailbox> {
        Arc::new(Mailbox {
            posted: Mutex::default(),
            wake: Box::new(wake),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Posted> {
        self.posted.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Leaves something; `call`: the window looks at it soon, not at its next turn.
    fn post(&self, call: bool, change: impl FnOnce(&mut Posted)) {
        let call = {
            let mut posted = self.lock();
            if posted.closed {
                return;
            }
            change(&mut posted);
            call && !std::mem::replace(&mut posted.called, true)
        };
        if call {
            (self.wake)();
        }
    }

    fn say(&self, news: News) {
        self.post(true, |posted| posted.news.push(news));
    }

    /// The thread of the page ended with a panic.
    pub(super) fn say_gone(&self) {
        self.post(true, |posted| posted.gone = true);
    }

    pub(super) fn take(&self) -> Posted {
        std::mem::take(&mut *self.lock())
    }

    /// The window is done with the page: what it says from now on goes nowhere, and its
    /// questions have the answer that a user who does nothing gives.
    pub(super) fn close(&self) {
        let left = std::mem::replace(
            &mut *self.lock(),
            Posted {
                closed: true,
                ..Posted::default()
            },
        );
        drop(left);
    }
}

/// The dialogs of a page that has a thread of its own: the window asks the user.
pub(super) fn dialogs_through(mailbox: &Arc<Mailbox>) -> DialogHandler {
    let mailbox = Arc::clone(mailbox);
    std::rc::Rc::new(move |dialog| {
        let (answer, answered) = mpsc::channel();
        mailbox.say(News::Dialog(Question::of(dialog), answer));
        // A window that is gone dismisses the dialog.
        answered.recv().unwrap_or_default()
    })
}

/// The clipboard of a page that has a thread of its own: the window has it.
pub(super) struct ClipboardThrough(pub(super) Arc<Mailbox>);

impl SystemClipboard for ClipboardThrough {
    fn read(&mut self) -> ClipboardContents {
        let (answer, answered) = mpsc::channel();
        self.0.say(News::ReadClipboard(answer));
        answered.recv().unwrap_or_default()
    }

    fn write(&mut self, contents: &ClipboardContents) {
        self.0.say(News::WriteClipboard(contents.clone()));
    }
}

/// A place in the window. The zoom of the page decides which point of the page it is,
/// so the page finds that out when it gets there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    /// In device px of the window.
    pub(super) position: PhysicalPosition<f64>,
    /// The rows of the toolbar above the page.
    pub(super) rows: f32,
    /// The scale of the desktop.
    pub(super) scale: f32,
}

impl Place {
    /// The point in CSS px of the page.
    pub(super) fn on(&self, page: &Page) -> (f32, f32) {
        let scale = self.scale * page.shown_zoom() as f32;
        window_to_page(self.position, self.rows, scale)
    }
}

/// What the window wants from a page.
pub(super) enum Order {
    /// The pointer moved.
    Move(Place),
    /// The page area has another size: in CSS px at zoom 1, the scale of the desktop.
    Viewport {
        size: Size,
        scale: f32,
        target: Option<Target>,
    },
    /// The mouse moved by this much (CSS px) while the page has the pointer.
    Motion(f32, f32),
    /// The wheel turned: `by` CSS px at `place`, or for the page itself.
    /// `notches`: each turn is a step, which moves over some frames. `moved`: `None` if
    /// the page decides what scrolls.
    Wheel {
        place: Option<Place>,
        by: (f32, f32),
        notches: bool,
        moved: Option<Moved>,
    },
    /// Anything else.
    Run(Box<dyn FnOnce(&mut Host) + Send>),
}

/// How far the window has moved the viewport of a document for an order (ADR 0192).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Moved {
    /// [`swb_engine::MovingPage::document`].
    pub(super) document: u64,
    pub(super) by: (f32, f32),
}

/// Adds an order to those that wait. The page of a slow script finds one move, one motion
/// and one turn of the wheel in place of all of them.
fn add(waiting: &mut Vec<Order>, order: Order) {
    match (waiting.last_mut(), &order) {
        (Some(last @ Order::Move(_)), Order::Move(_)) => *last = order,
        (
            Some(Order::Viewport {
                size,
                scale,
                target,
            }),
            Order::Viewport {
                size: now,
                scale: its,
                target: next,
            },
        ) => {
            (*size, *scale) = (*now, *its);
            *target = next.or(*target);
        }
        (Some(Order::Motion(x, y)), Order::Motion(dx, dy)) => {
            *x += dx;
            *y += dy;
        }
        (
            Some(Order::Wheel {
                place,
                by,
                notches,
                moved,
            }),
            Order::Wheel {
                place: at,
                by: (dx, dy),
                notches: also,
                moved: more,
            },
        ) if place == at
            && notches == also
            && moved.map(|m| m.document) == more.map(|m| m.document) =>
        {
            by.0 += dx;
            by.1 += dy;
            if let (Some(moved), Some(more)) = (moved, more) {
                moved.by.0 += more.by.0;
                moved.by.1 += more.by.1;
            }
        }
        _ => waiting.push(order),
    }
}

/// What the thread of a page gets.
pub(super) enum Message {
    /// An order and its number.
    Order(u64, Order),
    /// The network, another page or the GPU process has something.
    Wake,
    /// The window is done with the page. (Its thread cannot see that from the channel:
    /// the network of the page has a sender too.)
    End,
}

/// How a page behind the active one runs: its timers at a low rate, messages of other
/// windows and news of the network at once, but not without end.
#[derive(Clone, Copy, Debug, Default)]
struct Pace {
    /// The next turn with timers: `None` for at once.
    timers: Option<Instant>,
    /// The turns since the last one with timers.
    rounds: u32,
}

/// What such a page does at a turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turn {
    All,
    WithoutTimers,
    /// It waits until then.
    Wait(Instant),
}

impl Pace {
    fn turn(&mut self, now: Instant) -> Turn {
        match self.timers {
            Some(timers) if timers > now => {
                if self.rounds >= HIDDEN_ROUNDS {
                    return Turn::Wait(timers);
                }
                self.rounds += 1;
                Turn::WithoutTimers
            }
            _ => {
                self.rounds = 0;
                Turn::All
            }
        }
    }
}

/// A page behind the active one.
#[derive(Clone, Copy, Debug, Default)]
struct Hidden {
    /// When its event loop runs next.
    turn: Option<Instant>,
    pace: Pace,
}

/// A page with what runs around it.
pub(super) struct Host {
    pub(super) page: Page,
    mailbox: Arc<Mailbox>,
    /// The page has this thread for itself.
    own_thread: bool,
    requests: PageRequests,
    hidden: Option<Hidden>,
    painter: Painter,
    /// The run of the frames ([`PageFrame::run`]).
    run: u32,
    /// How the window takes frames; `None` before its first wish.
    target: Option<Target>,
    /// The window takes a frame.
    asked: bool,
    /// The next frame comes also if the page did not change.
    stale: bool,
    /// The state that the window knows.
    known: PageState,
    /// The number of the last order.
    seen: u64,
    /// The window waits for the end of an order.
    awaited: bool,
    /// The window knows that the page wants to close.
    closing: bool,
    log_media: bool,
}

impl Host {
    pub(super) fn new(page: Page, mailbox: Arc<Mailbox>, own_thread: bool) -> Host {
        Host {
            page,
            mailbox,
            own_thread,
            requests: PageRequests::default(),
            hidden: None,
            painter: Painter::default(),
            run: 0,
            target: None,
            asked: false,
            stale: true,
            known: PageState::default(),
            seen: 0,
            awaited: false,
            closing: false,
            log_media: super::framelog::is_on(),
        }
    }

    /// Carries out an order. `number`: the one of the last order that arrived.
    pub(super) fn obey(&mut self, number: u64, order: Order) {
        self.seen = number;
        let page = &mut self.page;
        match order {
            Order::Move(place) => {
                let (x, y) = place.on(page);
                page.mouse_move(x, y);
            }
            Order::Viewport {
                size,
                scale,
                target,
            } => {
                page.set_viewport(size, scale);
                if let Some(target) = target {
                    self.set_target(target);
                }
            }
            Order::Motion(dx, dy) => {
                page.pointer_motion(dx, dy);
            }
            Order::Wheel {
                place,
                by,
                moved: Some(moved),
                ..
            } => {
                let place = place.map(|place| place.on(page));
                let place = place.map(|(x, y)| (x, y.max(0.0)));
                page.wheel_moved(moved.document, place, by, moved.by);
                // The window waits for a frame with this order, also if it looks the same.
                self.stale = true;
            }
            Order::Wheel {
                place,
                by: (dx, dy),
                notches,
                moved: None,
            } => {
                let smooth = page.smooth_user_scroll();
                page.set_smooth_user_scroll(smooth && notches);
                if let Some(place) = place {
                    let (x, y) = place.on(page);
                    page.wheel(x, y.max(0.0), dx, dy);
                } else {
                    page.wheel_page(dx, dy);
                }
                page.set_smooth_user_scroll(smooth);
            }
            Order::Run(run) => run(self),
        }
    }

    pub(super) fn say(&self, news: News) {
        self.mailbox.say(news);
    }

    /// The window waits for the end of this order: it hears of it at once.
    pub(super) fn answer(&mut self) {
        self.awaited = true;
    }

    /// A request of the automation server.
    pub(super) fn request(&mut self, request: swb_automation::PageRequest) {
        self.requests.execute(&mut self.page, request);
    }

    /// The page goes behind another one.
    pub(super) fn hide(&mut self) {
        self.page.set_window_hidden(true);
        self.page.set_window_focus(false);
        self.hidden = Some(Hidden {
            turn: Some(Instant::now()),
            pace: Pace::default(),
        });
        // The window does not keep the textures either.
        self.painter = Painter::default();
        self.asked = false;
        self.stale = true;
        self.set_importance(false);
    }

    /// The page is the active one again.
    pub(super) fn show(&mut self) {
        self.hidden = None;
        self.page.set_window_hidden(false);
        // Another tab can have changed the zoom of the host.
        self.page.refresh_zoom();
        self.set_importance(true);
    }

    #[cfg_attr(not(target_os = "macos"), allow(clippy::unused_self))]
    fn set_importance(&self, shown: bool) {
        #[cfg(target_os = "macos")]
        if self.own_thread {
            swb_macos::set_thread_shown(shown);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = shown;
    }

    /// The window takes the next frame. A new `run` starts without textures.
    pub(super) fn ask_frame(&mut self, run: u32, target: Target) {
        if run != self.run {
            self.run = run;
            self.painter = Painter::default();
            self.stale = true;
        }
        self.set_target(target);
        self.asked = true;
    }

    /// The size of the window changed.
    pub(super) fn set_target(&mut self, target: Target) {
        self.stale |= self.target.replace(target) != Some(target);
    }

    /// Something from outside may have news for the page.
    pub(super) fn wake(&mut self) {
        match &mut self.hidden {
            Some(hidden) => hidden.turn = Some(Instant::now()),
            None => {
                self.page.process_network();
            }
        }
    }

    /// A turn of the event loop of the page: the timers and other tasks that are due.
    /// Returns true if something changed.
    pub(super) fn turn(&mut self) -> bool {
        let changed = if self.hidden.is_some() {
            self.hidden_turn()
        } else {
            self.page.pump().changed
        };
        self.requests.answer_waiters(&mut self.page);
        self.pass_wishes();
        changed
    }

    /// The turn of a page behind the active one, if one is due.
    fn hidden_turn(&mut self) -> bool {
        let now = Instant::now();
        let Some(hidden) = &mut self.hidden else {
            return false;
        };
        if hidden.turn.is_none_or(|turn| turn > now) {
            return false;
        }
        let page = &mut self.page;
        let turn = hidden.pace.turn(now);
        let pump = match turn {
            Turn::All => page.pump(),
            Turn::WithoutTimers => page.pump_without_timers(),
            Turn::Wait(until) => {
                hidden.turn = Some(until);
                return false;
            }
        };
        let wait = if page.media_pipelines() > 0 {
            HIDDEN_MEDIA_TURN
        } else if page.is_loading() {
            Duration::ZERO
        } else {
            HIDDEN_TURN
        };
        if turn == Turn::All || wait.is_zero() {
            hidden.pace.timers = Some(now + wait);
        }
        hidden.turn = if page.has_window_messages() || page.network_behind() {
            // They are not timers: a sign-in goes on.
            Some(now)
        } else {
            let timers = hidden.pace.timers;
            let next = page.next_task_instant();
            next.map(|next| timers.map_or(next, |timers| next.max(timers)))
        };
        pump.changed
    }

    /// Tells the window what the page wants from it. A page that the user does not see
    /// opens no windows, panels or menus.
    fn pass_wishes(&mut self) {
        let shown = self.hidden.is_none();
        let page = &mut self.page;
        let mut news = Vec::new();
        let windows = page.take_new_windows();
        if shown && !windows.is_empty() {
            news.push(News::Windows(windows));
        }
        if let Some(request) = page.take_file_request() {
            if shown {
                news.push(News::Files(request));
            } else {
                page.give_files(None);
            }
        }
        if let Some(request) = page.take_choice_request().filter(|_| shown) {
            news.push(News::Choice(request));
        }
        match page.take_picker_request() {
            Some(request) if shown => news.push(News::Picker(Some(request))),
            Some(request) => page.give_picked(request.id, Picked::Closed),
            None if page.take_picker_end() => news.push(News::Picker(None)),
            None => {}
        }
        if page.wants_close() && !std::mem::replace(&mut self.closing, true) {
            news.push(News::Close);
        }
        if page.take_focus_request() {
            news.push(News::Focus);
        }
        let files = page.take_downloads();
        if !files.is_empty() {
            let empty = page.url().is_none() && !page.is_loading();
            news.push(News::Downloads { files, empty });
        }
        for news in news {
            self.say(news);
        }
    }

    /// When the event loop of the page runs next, if nothing comes from outside.
    pub(super) fn next_turn(&self) -> Option<Instant> {
        let page = match &self.hidden {
            Some(hidden) => hidden.turn,
            None => self.page.next_task_instant(),
        };
        earliest(page, self.requests.next_deadline())
    }

    /// Draws a frame if the window takes one and the last one is outdated.
    fn draw(&mut self) -> Option<PageFrame> {
        let target = self
            .target
            .filter(|_| self.asked && self.hidden.is_none())?;
        if !self.stale && !self.page.frame_outdated() {
            return None;
        }
        self.asked = false;
        self.stale = false;
        let mut frame = self.painter.draw(&mut self.page, target, self.run);
        frame.seen = self.seen;
        if self.log_media {
            frame.sync = self.page.media_sync_samples();
        }
        Some(frame)
    }

    /// Where the window shows the last frame of the page, if that is up to date.
    fn shown_target(&self) -> Option<Target> {
        let current = self.hidden.is_none() && !self.stale && !self.page.frame_outdated();
        self.target.filter(|_| current)
    }

    /// When [`Host::draw_ahead`] has something to do again although nothing happens.
    fn ahead_due(&self) -> Option<Instant> {
        self.painter.ahead_due(&self.page, self.shown_target()?)
    }

    /// Draws something near the viewport while the page has nothing to do, so that the
    /// window can scroll there without the page (ADR 0192). False if there is nothing.
    fn draw_ahead(&mut self) -> bool {
        let Some(target) = self.shown_target() else {
            return false;
        };
        let Some(mut frame) = self.painter.draw_ahead(&mut self.page, target, self.run) else {
            return false;
        };
        frame.seen = self.seen;
        self.mailbox
            .post(self.own_thread, |posted| posted.frames.push(frame));
        true
    }

    /// Gives the window what changed, and a frame if one is due (`draw`). The answers to
    /// requests go out after it, so that the window knows what they are about. Returns
    /// true if there is a frame.
    pub(super) fn publish(&mut self, draw: bool) -> bool {
        let frame = if draw { self.draw() } else { None };
        let drawn = frame.is_some();
        let changed = self.known.follow(&mut self.page);
        let state = changed.then(|| Box::new(self.known.clone()));
        let media = self.log_media.then(|| self.page.media_counters());
        let call = drawn || changed || std::mem::take(&mut self.awaited);
        // The thread of the window looks for itself.
        let call = call && self.own_thread;
        self.mailbox.post(call, |posted| {
            posted.seen = self.seen;
            posted.media = media;
            posted.frames.extend(frame);
            if state.is_some() {
                posted.state = state;
            }
        });
        self.requests.send_answers();
        drawn
    }

    /// The text that the user selected, for the primary selection of Linux.
    pub(super) fn offer_selection(&mut self) {
        let selected = self.page.selected_text();
        if !selected.is_empty() {
            self.say(News::Selected(selected));
        }
    }

    /// What the context menu for a press at `at` (CSS px of the window) is for, unless
    /// the page canceled the menu.
    pub(super) fn offer_menu(&mut self, at: (f32, f32)) {
        let page = &mut self.page;
        if page.allows_context_menu() {
            let menu = ContextMenu {
                at,
                link: page.hovered_link().cloned(),
                window: page.hovered_link_window(),
                selection: page.selected_text().trim().to_owned(),
                editing: page.has_editable_focus(),
            };
            self.say(News::ContextMenu(Box::new(menu)));
        }
    }

    /// Gives the page the key of a command first, as other browsers do: true if a
    /// listener canceled it and the command must not run.
    pub(super) fn takes(&mut self, key: &str, shift: bool) -> bool {
        let modifiers = Modifiers {
            meta: true,
            shift,
            ..Modifiers::default()
        };
        self.page
            .key_down(&Key::Character(key.to_owned()), modifiers)
    }

    /// A key press while the page has the focus. Typed text goes to the
    /// editable content that has the focus; Backspace outside it goes back
    /// in the history; Escape goes to the page and, if it does not handle
    /// it, stops the load. Every other key, with the clipboard shortcuts
    /// (Ctrl+C, Ctrl+X, Ctrl+V and the others, with Command on macOS), goes to
    /// the page: it handles the focus navigation, the activation, the scrolling
    /// and the editing keys, and its `copy`, `cut` and `paste` events come first.
    ///
    /// `modifiers` are those of the window, `own` those with the flag of the key itself.
    pub(super) fn press(&mut self, event: &KeyPress, modifiers: Modifiers, own: Modifiers) {
        let page = &mut self.page;
        let editing = page.has_editable_focus();
        // Ctrl+C, Ctrl+X, Ctrl+V and the other shortcuts of the clipboard go
        // to the page as keys: its `copy`, `cut` and `paste` come first
        // (`swb_engine::Page::set_clipboard`).
        match &event.logical_key {
            // Typed text (also composed characters and Space) without
            // shortcut modifiers. On macOS, Option is how a keyboard writes
            // further characters (`@` on many layouts), not a shortcut.
            _ if editing
                && !modifiers.ctrl
                && (MAC || !modifiers.alt)
                && !modifiers.meta
                && event
                    .text
                    .as_deref()
                    .is_some_and(|t| !t.chars().any(char::is_control)) =>
            {
                if let Some(text) = &event.text {
                    let mut chars = text.chars();
                    let single = chars.next().is_some() && chars.next().is_none();
                    if single && page.has_script_runtime() {
                        // One character is a key press for the page's
                        // key events; a composed string is only text.
                        page.key_down_repeating(
                            &typed_key(event.location, &event.logical_key, text),
                            modifiers,
                            event.repeat,
                        );
                    } else {
                        page.insert_text(text);
                    }
                }
            }
            WindowKey::Named(NamedKey::Backspace) if modifiers.is_empty() && !editing => {
                page.go_back();
            }
            // The page gets Escape first (it closes a popover or a dialog, and a
            // script may cancel it); the browser stops the load only when the
            // page did not handle it. (Before M15 step 7a the window kept the
            // key for the stop, so the player's menus did not close.)
            WindowKey::Named(NamedKey::Escape) => {
                if !page.key_down_repeating(&Key::Escape, modifiers, event.repeat) {
                    page.stop();
                }
            }
            _ => {
                if let Some(key) = engine_key_of(event) {
                    page.key_down_repeating(&key, own, event.repeat);
                }
            }
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.requests.end();
    }
}

/// The loop of the thread of a page, until the window is done with it.
pub(super) fn run(make: impl FnOnce() -> Host, inbox: &Receiver<Message>) {
    let mut host = with_pool(make);
    host.set_importance(host.hidden.is_none());
    let mut next = Some(Instant::now());
    loop {
        let first = wait(&mut host, inbox, next);
        let messages = first.into_iter().chain(inbox.try_iter());
        let Some(progress) = with_pool(|| round(&mut host, messages)) else {
            break;
        };
        next = wake_deadline(host.next_turn(), Instant::now(), progress);
    }
    with_pool(move || drop(host));
}

/// Waits for a message, at most until `next`. The page draws ahead in that time.
fn wait(host: &mut Host, inbox: &Receiver<Message>, next: Option<Instant>) -> Option<Message> {
    let ended = |message: Option<Message>| Some(message.unwrap_or(Message::End));
    loop {
        match inbox.try_recv() {
            Err(TryRecvError::Empty) => {}
            message => return ended(message.ok()),
        }
        let room = next.is_none_or(|next| next > Instant::now() + ROOM_AHEAD);
        if room && with_pool(|| host.draw_ahead()) {
            continue;
        }
        let again = host.ahead_due().filter(|_| room);
        let Some(until) = earliest(next, again) else {
            return ended(inbox.recv().ok());
        };
        match inbox.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Err(RecvTimeoutError::Timeout) if next == Some(until) => return None,
            Err(RecvTimeoutError::Timeout) => {}
            message => return ended(message.ok()),
        }
    }
}

/// One round of the loop: the messages that wait, a turn of the page, a frame.
/// Returns true if something changed, and `None` after [`Message::End`].
fn round(host: &mut Host, messages: impl Iterator<Item = Message>) -> Option<bool> {
    let mut orders = Vec::new();
    let (mut last, mut woken) = (host.seen, false);
    for message in messages {
        match message {
            Message::End => return None,
            Message::Wake => woken = true,
            Message::Order(number, order) => {
                last = number;
                add(&mut orders, order);
            }
        }
    }
    if woken {
        host.wake();
    }
    let ordered = !orders.is_empty();
    for order in orders {
        host.obey(last, order);
    }
    let changed = host.turn();
    Some(host.publish(true) || changed || ordered)
}

#[cfg(target_os = "macos")]
use swb_macos::with_pool;

#[cfg(not(target_os = "macos"))]
fn with_pool<T>(work: impl FnOnce() -> T) -> T {
    work()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hidden_page_has_slow_timers_and_a_limit_of_rounds() {
        let start = Instant::now();
        let mut pace = Pace::default();
        assert_eq!(pace.turn(start), Turn::All);
        let timers = start + HIDDEN_TURN;
        pace.timers = Some(timers);
        for _ in 0..HIDDEN_ROUNDS {
            assert_eq!(pace.turn(start), Turn::WithoutTimers);
        }
        assert_eq!(pace.turn(start), Turn::Wait(timers));
        assert_eq!(pace.turn(timers), Turn::All);
        pace.timers = Some(timers + HIDDEN_TURN);
        assert_eq!(pace.turn(timers), Turn::WithoutTimers);
    }

    #[test]
    fn orders_that_wait_become_one() {
        let place = |x| Place {
            position: PhysicalPosition::new(x, 100.0),
            rows: 80.0,
            scale: 1.0,
        };
        let wheel = |x, by| Order::Wheel {
            place: Some(place(x)),
            by,
            notches: true,
            moved: None,
        };
        let moved = |document, by: (f32, f32)| Order::Wheel {
            place: Some(place(3.0)),
            by,
            notches: true,
            moved: Some(Moved {
                document,
                by: (0.0, by.1 / 2.0),
            }),
        };
        let mut waiting = Vec::new();
        add(&mut waiting, Order::Move(place(1.0)));
        add(&mut waiting, Order::Move(place(2.0)));
        add(&mut waiting, wheel(2.0, (0.0, 5.0)));
        add(&mut waiting, wheel(2.0, (1.0, 7.0)));
        // Another place can have another scroller.
        add(&mut waiting, wheel(3.0, (0.0, 1.0)));
        // The window has moved the viewport for these.
        add(&mut waiting, moved(1, (0.0, 4.0)));
        add(&mut waiting, moved(1, (0.0, 6.0)));
        add(&mut waiting, moved(2, (0.0, 2.0)));
        add(&mut waiting, Order::Motion(1.0, 2.0));
        add(&mut waiting, Order::Motion(3.0, 4.0));
        // Nothing moves past an order between.
        add(&mut waiting, Order::Run(Box::new(|_| {})));
        add(&mut waiting, Order::Motion(5.0, 6.0));
        let text: Vec<String> = waiting
            .iter()
            .map(|order| match order {
                Order::Move(place) => format!("move {}", place.position.x),
                Order::Viewport { .. } => "viewport".to_owned(),
                Order::Motion(x, y) => format!("motion {x} {y}"),
                Order::Wheel {
                    by: (x, y),
                    moved: Some(Moved { by: (dx, dy), .. }),
                    ..
                } => format!("wheel {x} {y} moved {dx} {dy}"),
                Order::Wheel { by: (x, y), .. } => format!("wheel {x} {y}"),
                Order::Run(_) => "run".to_owned(),
            })
            .collect();
        let expected = [
            "move 2",
            "wheel 1 12",
            "wheel 0 1",
            "wheel 0 10 moved 0 5",
            "wheel 0 2 moved 0 1",
            "motion 4 6",
            "run",
            "motion 5 6",
        ];
        assert_eq!(text, expected);
    }

    #[test]
    fn a_closed_mailbox_answers_no_question() {
        let mailbox = Mailbox::new(|| {});
        let dialogs = dialogs_through(&mailbox);
        mailbox.close();
        let answer = dialogs(&Dialog {
            kind: DialogKind::Confirm,
            message: "?",
            origin: None,
            may_block: false,
        });
        assert_eq!(answer.accepted, None);
        assert!(mailbox.take().news.is_empty());
    }
}
