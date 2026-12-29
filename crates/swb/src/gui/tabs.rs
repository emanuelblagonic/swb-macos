//! Tabs. The page of the active tab is [`App::page`]; the pages of the others
//! wait here, hidden, with what the toolbar showed for them. They go on
//! loading and running their timers (at most once a second, as in other
//! browsers), but paint nothing.
//!
//! All pages run on the main thread. They share the network client (cookies,
//! cache) and `localStorage`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use swb_engine::{Download, FontContext, NewWindow, Page, PageClock, PageConfig, TextEdit, Url};
use swb_net::Fetcher;
use winit::event_loop::EventLoopProxy;

use super::chrome::TabLabel;
use super::profile::Session;
use super::{App, ShownCursor, UserEvent, earliest};

/// How often the timers of a page behind another run.
const HIDDEN_TURN: Duration = Duration::from_secs(1);
/// The same while it plays sound: its next data must arrive in time.
const HIDDEN_MEDIA_TURN: Duration = Duration::from_millis(100);
/// How often such a page runs for messages and the network between two turns of its
/// timers: two pages can answer each other without end.
const HIDDEN_ROUNDS: u32 = 50;
/// How many closed tabs can be opened again.
const MAX_CLOSED: usize = 25;

/// How pages are made: what all tabs have in common.
pub(super) struct PageMaker {
    pub(super) fetcher: Arc<dyn Fetcher>,
    pub(super) fonts: Box<dyn Fn() -> FontContext>,
    pub(super) proxy: EventLoopProxy<UserEvent>,
    pub(super) scripts_allowed: bool,
    pub(super) javascript: bool,
    pub(super) animations: bool,
    pub(super) dark: bool,
    pub(super) clock: PageClock,
    #[cfg(feature = "media")]
    pub(super) audio: Option<Arc<swb_media::output::Output>>,
    pub(super) local_storage: Option<swb_engine::SharedStorage>,
    /// The `BroadcastChannel`s of the tabs reach each other.
    pub(super) broadcasts: swb_engine::BroadcastGroup,
    /// The windows that the pages open know each other.
    pub(super) windows: swb_engine::WindowGroup,
    /// The databases of `IndexedDB`, which all tabs have: in memory, or in the profile.
    pub(super) databases: swb_engine::Databases,
    /// The zoom of each host, which all tabs have.
    pub(super) zooms: swb_engine::ZoomHosts,
    /// Shows the dialogs of scripts.
    pub(super) dialogs: Option<swb_engine::DialogHandler>,
    /// The system clipboard, which all tabs and the window share.
    pub(super) clipboard: super::clipboard::SharedClipboard,
}

impl PageMaker {
    /// A page for the tab `id`, whose network events carry that number.
    pub(super) fn make(&mut self, id: u32) -> Page {
        let proxy = self.proxy.clone();
        let config = PageConfig {
            fetcher: Arc::clone(&self.fetcher),
            notify: Arc::new(move || {
                // The event loop may already be gone at shutdown.
                let _ = proxy.send_event(UserEvent::Network(id));
            }),
            network_threads: PageConfig::DEFAULT_NETWORK_THREADS,
            scripts_allowed: self.scripts_allowed,
        };
        let mut page = Page::new(config, (self.fonts)(), super::SIZE_WITHOUT_WINDOW, 1.0);
        crate::webgl::give_host(&mut page);
        page.set_javascript(self.javascript && self.scripts_allowed);
        page.set_clock(self.clock.clone());
        page.set_animations(self.animations);
        page.set_color_scheme(self.dark);
        #[cfg(feature = "media")]
        page.set_audio_output(self.audio.clone());
        // The window paints frames: running animations get a rendering
        // update at each frame (ADR 0044 section 8).
        page.set_paints_frames(true);
        // A request for the pointer lock waits for the window's answer: it
        // grabs the cursor (M23 step 7b, `lock.rs`).
        page.set_pointer_lock_host(swb_engine::PointerLockHost::Ask);
        // Scrollbars take no space; overlay indicators show what scrolls.
        page.set_scroll_indicators(true);
        let clipboard = super::clipboard::SystemClipboardHandle(self.clipboard.clone());
        page.set_clipboard(Box::new(clipboard));
        page.set_opens_windows(super::BROWSER_UI);
        page.set_takes_downloads(super::BROWSER_UI);
        page.set_chooses_files(super::BROWSER_UI);
        page.set_shows_choices(super::BROWSER_UI);
        page.set_dialogs(self.dialogs.clone());
        page.set_broadcast_group(&self.broadcasts);
        if super::BROWSER_UI {
            page.set_window_group(&self.windows);
            page.set_agent_limits(swb_engine::AgentLimits::for_a_window());
        }
        page.set_databases(&self.databases);
        page.share_zooms(self.zooms.clone());
        match &self.local_storage {
            Some(store) => page.set_local_storage(store),
            None => self.local_storage = Some(std::rc::Rc::clone(page.local_storage())),
        }
        page
    }
}

/// The page of a tab that is not active.
pub(super) struct Parked {
    page: Page,
    address: TextEdit,
    focused: bool,
    /// See `App::visited`.
    visited: Option<String>,
    /// When its event loop runs next.
    turn: Option<Instant>,
    pace: Pace,
}

/// How fast a parked page runs: its timers at a low rate, messages of other windows and
/// news of the network at once, but not without end.
#[derive(Clone, Copy, Debug, Default)]
struct Pace {
    /// The next turn with timers: `None` for at once.
    timers: Option<Instant>,
    /// The turns since the last one with timers.
    rounds: u32,
}

/// What a parked page does at a turn.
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

/// The place of a page in the tab strip.
pub(super) struct Slot<P> {
    /// The number in the page's network events.
    pub(super) id: u32,
    /// `None` for the active tab: its page is in the window.
    parked: Option<P>,
    /// The tab whose page opened this one.
    opener: Option<u32>,
}

/// The tabs of the window, in order. There is always one, and exactly the
/// active one has no parked page.
pub(super) struct Slots<P> {
    list: Vec<Slot<P>>,
    active: usize,
    next_id: u32,
}

impl<P> Slots<P> {
    /// One tab, active, with the number 0.
    pub(super) fn new() -> Self {
        Slots {
            list: vec![Slot {
                id: 0,
                parked: None,
                opener: None,
            }],
            active: 0,
            next_id: 1,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.list.len()
    }

    pub(super) fn active(&self) -> usize {
        self.active
    }

    pub(super) fn active_id(&self) -> u32 {
        self.list.get(self.active).map_or(0, |slot| slot.id)
    }

    fn take_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id - 1
    }

    /// Adds a page behind the active one: next to it (after the other tabs that it
    /// opened) with an opener, else at the end. Returns its index.
    fn add(&mut self, id: u32, parked: P, by_active: bool) -> usize {
        let opener = by_active.then(|| self.active_id());
        let index = if by_active {
            let own = self.list.iter().skip(self.active + 1);
            self.active + 1 + own.take_while(|slot| slot.opener == opener).count()
        } else {
            self.list.len()
        };
        self.list.insert(
            index,
            Slot {
                id,
                parked: Some(parked),
                opener,
            },
        );
        if index <= self.active {
            self.active += 1;
        }
        index
    }

    /// Makes the tab `index` active: `swap` exchanges its page with the one of the
    /// active tab, which waits here from now on. Nothing happens if there is no such
    /// tab or it is active.
    fn activate(&mut self, index: usize, swap: impl FnOnce(&mut P)) {
        let Some(mut page) = self.list.get_mut(index).and_then(|slot| slot.parked.take()) else {
            return;
        };
        swap(&mut page);
        if let Some(slot) = self.list.get_mut(self.active) {
            slot.parked = Some(page);
        }
        self.active = index;
    }

    /// The tab to show after the active one closes: its opener, else the one after
    /// it, else the one before it. `None` for the only tab.
    fn after_close(&self) -> Option<usize> {
        let opener = self.list.get(self.active)?.opener;
        let opener = opener.and_then(|id| self.list.iter().position(|slot| slot.id == id));
        let after = (self.active + 1 < self.list.len()).then_some(self.active + 1);
        opener.or(after).or_else(|| self.active.checked_sub(1))
    }

    /// Removes a tab that is not active and gives its page.
    fn remove(&mut self, index: usize) -> Option<P> {
        if index == self.active {
            return None;
        }
        self.list.get(index)?;
        let slot = self.list.remove(index);
        if index < self.active {
            self.active -= 1;
        }
        slot.parked
    }

    /// Moves the active tab to `index`.
    fn move_active(&mut self, index: usize) {
        if index < self.list.len() && index != self.active {
            let slot = self.list.remove(self.active);
            self.list.insert(index, slot);
            self.active = index;
        }
    }
}

/// The tabs of the window.
pub(super) struct Tabs {
    pub(super) slots: Slots<Parked>,
    /// The addresses of the tabs that were closed, the last one at the end.
    closed: Vec<Url>,
}

impl Tabs {
    pub(super) fn new() -> Self {
        Tabs {
            slots: Slots::new(),
            closed: Vec::new(),
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn can_reopen(&self) -> bool {
        !self.closed.is_empty()
    }

    /// The pages follow the window's light or dark theme.
    pub(super) fn set_dark(&mut self, dark: bool) {
        for (_, parked) in self.parked_mut() {
            parked.page.set_color_scheme(dark);
        }
    }

    fn parked_mut(&mut self) -> impl Iterator<Item = (u32, &mut Parked)> {
        self.slots
            .list
            .iter_mut()
            .filter_map(|slot| slot.parked.as_mut().map(|parked| (slot.id, parked)))
    }

    /// The addresses of the tabs in order; `page` is the active one.
    pub(super) fn session(&self, page: &Page) -> Session {
        let mut session = Session::default();
        for (index, slot) in self.slots.list.iter().enumerate() {
            let page = slot.parked.as_ref().map_or(page, |parked| &parked.page);
            if let Some(url) = page.url().filter(|url| url.as_str() != "about:blank") {
                if index == self.slots.active {
                    session.active = session.urls.len();
                }
                session.urls.push(super::profile::kept_url(url));
            }
        }
        session
    }

    /// True if a page opened the active tab.
    pub(super) fn active_has_opener(&self) -> bool {
        let slot = self.slots.list.get(self.slots.active);
        slot.is_some_and(|slot| slot.opener.is_some())
    }

    #[cfg(target_os = "macos")]
    pub(super) fn forget_closed(&mut self) {
        self.closed.clear();
    }

    /// The files that the pages behind the active one want to save. The tabs whose
    /// page is `empty` were opened only for a file: they close.
    pub(super) fn take_parked_downloads(&mut self, empty: impl Fn(&Page) -> bool) -> Vec<Download> {
        let mut found = Vec::new();
        for index in (0..self.slots.list.len()).rev() {
            let Some(slot) = self.slots.list.get_mut(index) else {
                continue;
            };
            let opened = slot.opener.is_some();
            let Some(parked) = slot.parked.as_mut() else {
                continue;
            };
            let files = parked.page.take_downloads();
            if !files.is_empty() && opened && empty(&parked.page) {
                self.slots.remove(index);
            }
            found.extend(files);
        }
        found
    }

    /// The network of the tab `id` has news.
    pub(super) fn network_event(&mut self, id: u32) {
        for (parked, page) in self.parked_mut() {
            if parked == id {
                page.turn = Some(Instant::now());
            }
        }
    }
}

/// The title that the tab of `page` shows.
fn label(page: &Page) -> TabLabel {
    let title = page.title();
    let title = if title.trim().is_empty() {
        match page.url() {
            Some(url) if url.as_str() != "about:blank" => {
                url.host_str().unwrap_or(url.as_str()).to_owned()
            }
            _ => "New Tab".to_owned(),
        }
    } else {
        title.to_owned()
    };
    TabLabel {
        title,
        loading: page.is_loading(),
    }
}

impl App {
    /// The titles of the tabs, for the strip and the menu.
    pub(super) fn tab_labels(&self) -> Vec<TabLabel> {
        let slots = self.tabs.slots.list.iter();
        slots
            .map(|slot| {
                label(
                    slot.parked
                        .as_ref()
                        .map_or(&self.page, |parked| &parked.page),
                )
            })
            .collect()
    }

    /// Runs the event loops of the pages behind the active one that are due.
    /// Returns when the next one is.
    pub(super) fn pump_parked(&mut self) -> Option<Instant> {
        let now = Instant::now();
        let mut next = None;
        for (_, parked) in self.tabs.parked_mut() {
            if parked.turn.is_some_and(|turn| turn <= now) {
                let turn = parked.pace.turn(now);
                match turn {
                    Turn::All => parked.page.pump(),
                    Turn::WithoutTimers => parked.page.pump_without_timers(),
                    Turn::Wait(until) => {
                        parked.turn = Some(until);
                        next = earliest(next, parked.turn);
                        continue;
                    }
                };
                // A page that the user does not see opens no windows.
                parked.page.take_new_windows();
                if parked.page.take_file_request().is_some() {
                    parked.page.give_files(None);
                }
                parked.page.take_choice_request();
                let wait = if parked.page.media_pipelines() > 0 {
                    HIDDEN_MEDIA_TURN
                } else if parked.page.is_loading() {
                    Duration::ZERO
                } else {
                    HIDDEN_TURN
                };
                if turn == Turn::All || wait.is_zero() {
                    parked.pace.timers = Some(now + wait);
                }
                parked.turn = if parked.page.has_window_messages() || parked.page.network_behind() {
                    // They are not timers: a sign-in goes on.
                    Some(now)
                } else {
                    let timers = parked.pace.timers;
                    let next = parked.page.next_task_instant();
                    next.map(|next| timers.map_or(next, |timers| next.max(timers)))
                };
            }
            next = earliest(next, parked.turn);
        }
        next
    }

    /// Opens a tab with a new page, next to the active one if its page asked for it
    /// (`by_page`), and shows it if `foreground`.
    fn add_tab(&mut self, by_page: bool, foreground: bool, start: impl FnOnce(&mut Page)) {
        let id = self.tabs.slots.take_id();
        let mut page = self.maker.make(id);
        // Not the viewport of the active page, which has that page's zoom.
        let (viewport, scale) = self.viewport_at_zoom_1();
        page.set_viewport(viewport, scale);
        page.set_window_hidden(true);
        page.set_window_focus(false);
        start(&mut page);
        let parked = Parked {
            page,
            address: TextEdit::new(),
            focused: false,
            visited: None,
            turn: Some(Instant::now()),
            pace: Pace::default(),
        };
        let index = self.tabs.slots.add(id, parked, by_page);
        if foreground {
            self.show_tab(index);
        }
    }

    /// A new empty tab with the focus in the address field.
    pub(super) fn new_tab(&mut self) {
        self.add_tab(false, true, |_| {});
        self.toolbar.focused = true;
        self.sync_page_focus();
    }

    /// A new tab with `url`, after a command of the user or of another application.
    pub(super) fn open_tab(&mut self, url: Url) {
        // An empty tab is not worth keeping.
        if self.page.url().is_none() && !self.page.is_loading() {
            self.toolbar.focused = false;
            self.page.navigate(url);
            self.sync_address();
            return;
        }
        self.add_tab(false, true, |page| page.navigate(url));
    }

    /// The windows that the page asked for become tabs.
    pub(super) fn open_new_windows(&mut self) {
        for window in self.page.take_new_windows() {
            self.open_window(window);
        }
    }

    /// Closes the tabs that scripts closed, and shows the one that a page asked for.
    pub(super) fn follow_window_requests(&mut self) {
        while let Some(index) = self.tab_where(Page::wants_close) {
            if self.tabs.slots.len() == 1 {
                // A script does not end the browser.
                self.new_tab();
            }
            self.close_tab(index);
        }
        if let Some(index) = self.tab_where(Page::take_focus_request) {
            self.show_tab(index);
        }
    }

    /// The first tab for whose page `test` holds.
    fn tab_where(&self, test: impl Fn(&Page) -> bool) -> Option<usize> {
        self.tabs
            .slots
            .list
            .iter()
            .position(|slot| test(slot.parked.as_ref().map_or(&self.page, |p| &p.page)))
    }

    /// Asks the user for the files that the page wants. The panel can take the release
    /// of the button.
    pub(super) fn choose_files(&mut self) {
        let Some(request) = self.page.take_file_request() else {
            return;
        };
        self.end_lock();
        #[cfg(target_os = "macos")]
        let files = self.ask_for_files(&request);
        // Without a panel the page does not ask (`Page::set_chooses_files`).
        #[cfg(not(target_os = "macos"))]
        let files = {
            let _ = request;
            None
        };
        if !self.page.give_files(files) {
            #[cfg(target_os = "macos")]
            self.say_files_too_large();
        }
        self.release_button();
    }

    /// Shows the list of the select that the user opened. The release of the button
    /// goes to the list: the page gets it here.
    pub(super) fn show_choices(&mut self) {
        let Some(request) = self.page.take_choice_request() else {
            return;
        };
        self.end_lock();
        #[cfg(target_os = "macos")]
        let choice = self.choose(&request);
        #[cfg(not(target_os = "macos"))]
        let choice = {
            let _ = request;
            None
        };
        self.page.give_choice(choice);
        self.release_button();
    }

    pub(super) fn open_window(&mut self, window: NewWindow) {
        let foreground = window.foreground;
        self.add_tab(true, foreground, |page| page.load_new_window(window));
    }

    /// Shows the tab `index`.
    pub(super) fn show_tab(&mut self, index: usize) {
        if index == self.tabs.slots.active() || index >= self.tabs.slots.len() {
            return;
        }
        // What the user began in this page ends. First the lock: its end moves the
        // mouse in the page.
        self.end_lock();
        self.finish_composition();
        self.flush_move();
        self.selecting = false;
        self.page_pressed = false;
        self.page_aux_pressed = [false; 2];
        self.last_press = None;
        self.close_find();
        self.page.mouse_leave();
        // The end of a trackpad gesture goes to the next tab.
        self.page.wheel_gesture(false);
        self.page.exit_fullscreen_fully();
        self.page.set_window_hidden(true);
        self.page.set_window_focus(false);
        self.page_focus_sent = false;

        self.tabs.slots.activate(index, |parked| {
            std::mem::swap(&mut parked.page, &mut self.page);
            std::mem::swap(&mut parked.address, &mut self.toolbar.address);
            std::mem::swap(&mut parked.focused, &mut self.toolbar.focused);
            std::mem::swap(&mut parked.visited, &mut self.visited);
            parked.turn = Some(Instant::now());
            parked.pace = Pace::default();
        });

        self.page.set_window_hidden(false);
        // Another tab can have changed the zoom of the host.
        self.page.refresh_zoom();
        self.update_viewport();
        self.sync_page_focus();
        self.composer = None;
        self.drawn = None;
        self.shown_title = None;
        self.shown_cursor = ShownCursor::Unset;
        self.sync_address();
    }

    /// Shows the tab `step` places further, round the ends.
    pub(super) fn step_tab(&mut self, step: isize) {
        let count = self.tabs.slots.len() as isize;
        let index = (self.tabs.slots.active() as isize + step).rem_euclid(count);
        self.show_tab(index as usize);
    }

    /// Closes the tab `index`. With the only one, the window closes.
    pub(super) fn close_tab(&mut self, index: usize) {
        if index == self.tabs.slots.active() {
            let Some(next) = self.tabs.slots.after_close() else {
                self.quit = true;
                return;
            };
            self.show_tab(next);
        }
        // The page's index is the same: showing a tab moves none.
        if let Some(parked) = self.tabs.slots.remove(index)
            && let Some(url) = parked.page.url()
            && url.as_str() != "about:blank"
        {
            if self.tabs.closed.len() >= MAX_CLOSED {
                self.tabs.closed.remove(0);
            }
            self.tabs.closed.push(url.clone());
        }
    }

    /// Opens the tab that was closed last.
    pub(super) fn reopen_tab(&mut self) {
        if let Some(url) = self.tabs.closed.pop() {
            self.open_tab(url);
        }
    }

    /// Moves the active tab to `index` (the user drags it).
    pub(super) fn move_tab(&mut self, index: usize) {
        self.tabs.slots.move_active(index);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parked_page_has_slow_timers_and_a_limit_of_rounds() {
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

    /// Tabs with letters as pages; the window has the page of the active one.
    struct Window {
        slots: Slots<char>,
        page: char,
    }

    impl Window {
        fn open(&mut self, page: char, by_active: bool) -> usize {
            let id = self.slots.take_id();
            self.slots.add(id, page, by_active)
        }

        fn show(&mut self, index: usize) {
            self.slots
                .activate(index, |page| std::mem::swap(page, &mut self.page));
        }

        fn order(&self) -> String {
            let pages = self.slots.list.iter();
            pages.map(|slot| slot.parked.unwrap_or(self.page)).collect()
        }
    }

    fn window() -> Window {
        Window {
            slots: Slots::new(),
            page: 'a',
        }
    }

    #[test]
    fn a_page_opens_tabs_next_to_itself() {
        let mut w = window();
        w.open('b', false);
        assert_eq!(w.open('c', true), 1);
        assert_eq!(w.open('d', true), 2, "after the first one that it opened");
        assert_eq!(w.order(), "acdb");
        w.show(2);
        assert_eq!((w.page, w.slots.active()), ('d', 2));
        assert_eq!(w.order(), "acdb");
        assert_eq!(w.slots.after_close(), Some(0), "back to the opener");
    }

    #[test]
    fn closing_a_tab_shows_a_neighbor() {
        let mut w = window();
        for page in ['b', 'c'] {
            w.open(page, false);
        }
        w.show(1);
        assert_eq!(w.slots.after_close(), Some(2));
        assert_eq!(w.slots.remove(1), None, "the active tab has no parked page");
        assert_eq!(w.slots.remove(0), Some('a'));
        assert_eq!((w.slots.active(), w.order().as_str()), (0, "bc"));
        w.show(1);
        assert_eq!(w.slots.after_close(), Some(0));
        assert_eq!(w.slots.remove(0), Some('b'));
        assert_eq!(w.slots.after_close(), None, "the last tab");
        assert_eq!(w.slots.remove(7), None);
    }

    #[test]
    fn the_active_tab_moves_and_stays_active() {
        let mut w = window();
        for page in ['b', 'c'] {
            w.open(page, false);
        }
        w.slots.move_active(2);
        assert_eq!((w.slots.active(), w.order().as_str()), (2, "bca"));
        w.slots.move_active(9);
        w.show(0);
        w.show(0);
        assert_eq!((w.page, w.order().as_str()), ('b', "bca"));
    }
}
