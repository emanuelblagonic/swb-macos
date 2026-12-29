//! Windows that know each other: the hub of the pages of a front end with tabs
//! (HTML "browsing context group", "opener browsing context",
//! <https://html.spec.whatwg.org/multipage/document-sequences.html#groupings-of-browsing-contexts>;
//! ADR 0171).
//!
//! The pages of two tabs stay separate: each has its own runtimes. What a page
//! knows of another one is a number. Each frame of a page that another page can
//! name has a number with [`WINDOW_BIT`], which the bindings use like the number
//! of a frame of another origin (`swb_web::FrameHost`), so all rules of
//! cross-origin objects hold for it. This module knows which page a number means,
//! and holds what one page leaves for another until that page's next turn: plain
//! data, no object of a runtime.
//!
//! *Life.* A page has a [`Seat`]. Its drop (the tab closed, a window that never
//! opened) ends the window: its numbers mean nothing from then on, `closed` reads
//! true, and what waited for it goes. A number is not used twice. The switch of the
//! browsing context group ([`Policy`]) gives the page another seat, so that for the
//! others the old window closed.
//!
//! *Bounds.* The messages that wait for a page count in its [`MessageRoom`] until
//! their delivery, besides the budget of the sender. One navigation waits for a page,
//! the last. A page has at most [`MAX_NUMBERS`] numbers.

use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use swb_net::{Headers, Origin, Url};
use swb_web::{MessageRoom, WINDOW_BIT, WindowMessage};

use crate::frames::{FrameId, Frames};
use crate::history::PostData;
use crate::referrer::Initiator;

/// The most frames of one page that other pages can name: as many as a page has
/// frames, and some that are gone.
const MAX_NUMBERS: usize = 2 * crate::frames::MAX_FRAMES;

/// `Cross-Origin-Opener-Policy` (HTML §7.1.3,
/// <https://html.spec.whatwg.org/multipage/browsers.html#cross-origin-opener-policies>).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Policy {
    #[default]
    UnsafeNone,
    SameOriginAllowPopups,
    SameOrigin,
    NoopenerAllowPopups,
}

impl Policy {
    /// The policy of a response from `url`: only a secure context has one. The header is
    /// a structured item, a token with parameters; another value is no policy.
    pub(crate) fn of_response(url: &Url, headers: &Headers) -> Policy {
        if !swb_net::is_potentially_trustworthy(url) {
            return Policy::UnsafeNone;
        }
        let mut values = headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("cross-origin-opener-policy"))
            .map(|(_, value)| value);
        let (Some(value), None) = (values.next(), values.next()) else {
            return Policy::UnsafeNone;
        };
        match value.split(';').next().unwrap_or_default().trim() {
            "same-origin" => Policy::SameOrigin,
            "same-origin-allow-popups" => Policy::SameOriginAllowPopups,
            "noopener-allow-popups" => Policy::NoopenerAllowPopups,
            _ => Policy::UnsafeNone,
        }
    }

    /// HTML "check if a COOP value requires a browsing context group switch", as
    /// measured in Chrome 159: the document of `new` takes the place of one of `old`.
    /// `initial`: that one is the initial `about:blank` of the window.
    fn switches(
        initial: bool,
        (old, old_origin): (Policy, Option<&Origin>),
        (new, new_origin): (Policy, &Origin),
    ) -> bool {
        use Policy::{NoopenerAllowPopups, SameOriginAllowPopups, UnsafeNone};
        if new == NoopenerAllowPopups {
            return true;
        }
        if old == UnsafeNone && new == UnsafeNone {
            return false;
        }
        if old == new && old_origin == Some(new_origin) {
            return false;
        }
        !(initial
            && new == UnsafeNone
            && matches!(old, SameOriginAllowPopups | NoopenerAllowPopups))
    }
}

/// True for `about:blank`, whose document has the origin of the one that asked for it.
pub(crate) fn is_about_blank(url: &Url) -> bool {
    url.scheme() == "about" && url.path() == "blank"
}

/// A navigation of a page that a script or a link of another one asked for.
#[derive(Debug)]
pub(crate) struct RemoteNavigation {
    pub(crate) what: Destination,
    pub(crate) initiator: Option<Initiator>,
    /// The asking document is in a sandbox without `allow-downloads`.
    pub(crate) no_file: bool,
}

/// Where a [`RemoteNavigation`] goes.
#[derive(Debug)]
pub(crate) enum Destination {
    /// A URL, with the body of a form; `true` replaces the entry of the history.
    Url(Url, Option<PostData>, bool),
    /// `location.reload()`.
    Reload,
}

/// What waits for a page.
#[derive(Debug, Default)]
pub(crate) struct Waiting {
    /// The messages and the frames that they are for, in the order of the calls.
    pub(crate) messages: VecDeque<(FrameId, WindowMessage)>,
    pub(crate) navigations: Vec<(FrameId, RemoteNavigation)>,
}

/// A page as the others see it.
#[derive(Default)]
struct Window {
    /// The browsing context group: names are looked up in it.
    group: u32,
    /// The number of the frame that opened it.
    opener: Option<u32>,
    /// `window.name` of the top level.
    name: String,
    /// The document of the top level.
    origin: Option<Origin>,
    url: Option<Url>,
    policy: Policy,
    /// The document is the initial `about:blank`.
    initial: bool,
    /// A page opened it, so scripts can close it.
    by_content: bool,
    /// `close()` was called; the front end closes the tab.
    closing: bool,
    /// `focus()` was called by a page that the user acts in.
    focus: bool,
    waiting: Waiting,
    room: MessageRoom,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    /// The numbers of its frames.
    numbers: HashMap<FrameId, u32>,
}

#[derive(Default)]
struct Table {
    windows: HashMap<u32, Window>,
    /// What each number means: a window and a frame of it.
    frames: HashMap<u32, (u32, FrameId)>,
    last_window: u32,
    last_group: u32,
    last_number: u32,
}

impl Table {
    fn add(&mut self, mut window: Window) -> u32 {
        if window.group == 0 {
            self.last_group = self.last_group.wrapping_add(1);
            window.group = self.last_group;
        }
        self.last_window = self.last_window.wrapping_add(1);
        self.windows.insert(self.last_window, window);
        self.last_window
    }

    /// The number of `frame` of the window `id`, made at its first need.
    fn number(&mut self, id: u32, frame: FrameId) -> Option<u32> {
        let window = self.windows.get_mut(&id)?;
        if let Some(&number) = window.numbers.get(&frame) {
            return Some(number);
        }
        if window.numbers.len() >= MAX_NUMBERS || self.last_number + 1 >= WINDOW_BIT {
            log::warn!("too many frames that know another window");
            return None;
        }
        self.last_number += 1;
        let number = WINDOW_BIT | self.last_number;
        window.numbers.insert(frame, number);
        self.frames.insert(number, (id, frame));
        Some(number)
    }

    fn window(&self, number: u32) -> Option<&Window> {
        self.windows.get(&self.frames.get(&number)?.0)
    }

    fn window_mut(&mut self, number: u32) -> Option<&mut Window> {
        self.windows.get_mut(&self.frames.get(&number)?.0)
    }

    /// True if the document that asks, in the window `own`, may navigate the frame `frame`
    /// of the window `id`; it reaches a window by its name under the same rule. Measured in
    /// Chrome 159: the frame that asks counts, not its page.
    ///
    /// - The frame that opened the window may.
    /// - The top level of a window may navigate the frame that opened it. Its frames may
    ///   not, not even those of its origin.
    /// - Else the document needs the origin of the window, or that of the opener or of a
    ///   frame around the opener.
    ///
    /// A document in a sandbox only navigates what it opened (HTML "allowed by sandboxing to
    /// navigate"; Chrome lets one with `allow-same-origin` do more). The hub does not know
    /// the origins of the frames of other pages, only those of their top levels.
    fn reaches(&self, own: u32, asking: Asking<'_>, (id, frame): (u32, FrameId)) -> bool {
        let (Some(record), Some(window)) =
            (asking.frames.get(asking.source), self.windows.get(&id))
        else {
            return false;
        };
        let opener = |window: &Window| self.frames.get(&window.opener?).copied();
        let opened_by = opener(window).filter(|_| frame == FrameId::TOP);
        if opened_by == Some((own, asking.source)) {
            return true;
        }
        if record.sandbox.sandboxed {
            return false;
        }
        if asking.source == FrameId::TOP
            && self.windows.get(&own).and_then(opener) == Some((id, frame))
        {
            return true;
        }
        let Some(origin) = record.origin.as_ref().filter(|_| frame == FrameId::TOP) else {
            return false;
        };
        let has_origin = |other: Option<&Origin>| other == Some(origin);
        has_origin(window.origin.as_ref())
            || opened_by.is_some_and(|(page, opener)| {
                if page == own {
                    let around = asking.frames.chain(opener);
                    let mut around = around.iter().filter_map(|&f| asking.frames.get(f));
                    around.any(|f| has_origin(f.origin.as_ref()))
                } else {
                    let page = self.windows.get(&page);
                    has_origin(page.and_then(|page| page.origin.as_ref()))
                }
            })
    }
}

/// The document that wants to do something to another window: that of the frame `source`
/// of the page with `frames`.
#[derive(Clone, Copy)]
pub(crate) struct Asking<'a> {
    pub(crate) frames: &'a Frames,
    pub(crate) source: FrameId,
}

/// The windows of a front end: the pages of its tabs know each other through it
/// ([`crate::Page::set_window_group`]).
#[derive(Clone, Default)]
pub struct WindowGroup(Arc<Mutex<Table>>);

impl std::fmt::Debug for WindowGroup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WindowGroup")
    }
}

impl WindowGroup {
    /// The table, for one look or one change: the pages of other threads wait
    /// (ADR 0191), and the thread that has it must not ask again.
    fn table(&self) -> MutexGuard<'_, Table> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The place of a page that no other page opened.
    pub(crate) fn seat(&self) -> Seat {
        self.sit(Window {
            initial: true,
            ..Window::default()
        })
    }

    fn sit(&self, window: Window) -> Seat {
        let id = self.table().add(window);
        Seat {
            group: self.clone(),
            id: Cell::new(id),
        }
    }

    /// The number of windows (tests).
    pub fn len(&self) -> usize {
        self.table().windows.len()
    }

    /// True without windows.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The window `id` is gone.
    fn end(&self, id: u32) {
        let gone = {
            let mut table = self.table();
            let gone = table.windows.remove(&id);
            for number in gone.iter().flat_map(|window| window.numbers.values()) {
                table.frames.remove(number);
            }
            gone
        };
        // Its messages go outside the borrow.
        drop(gone);
    }

    /// Does `change` to the window of `number` and wakes its page.
    fn leave(&self, number: u32, change: impl FnOnce(&mut Window, FrameId)) -> bool {
        let wake = {
            let mut table = self.table();
            let Some(&(id, frame)) = table.frames.get(&number) else {
                return false;
            };
            let Some(window) = table.windows.get_mut(&id) else {
                return false;
            };
            change(window, frame);
            window.wake.clone()
        };
        if let Some(wake) = wake {
            wake();
        }
        true
    }
}

/// What a new window starts with.
pub(crate) struct Opening<'a> {
    /// The frame that opens it.
    pub(crate) source: FrameId,
    /// The origin of its document, which the initial `about:blank` has too.
    pub(crate) origin: Option<Origin>,
    /// The new window has an opener.
    pub(crate) opener: bool,
    /// Its name: empty for `_blank`.
    pub(crate) name: &'a str,
}

/// The place of a page among the windows. Its drop ends the window.
#[derive(Debug)]
pub(crate) struct Seat {
    group: WindowGroup,
    /// The window: another one after the switch of the browsing context group.
    id: Cell<u32>,
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.group.end(self.id.get());
    }
}

impl Seat {
    fn own<R>(&self, read: impl FnOnce(&Window) -> R) -> Option<R> {
        self.group.table().windows.get(&self.id.get()).map(read)
    }

    fn change<R>(&self, change: impl FnOnce(&mut Window) -> R) -> Option<R> {
        let mut table = self.group.table();
        table.windows.get_mut(&self.id.get()).map(change)
    }

    /// The page that has the seat now: `wake` wakes its loop.
    pub(crate) fn take_place(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.change(|window| window.wake = Some(wake));
    }

    /// A window that a document of this page opens.
    pub(crate) fn open(&self, opening: &Opening<'_>) -> Seat {
        let mut window = Window {
            name: opening.name.to_owned(),
            by_content: true,
            initial: true,
            ..Window::default()
        };
        // HTML "window open steps", 7: a document in a frame of another origin than its
        // page, which has a policy, opens without an opener.
        let framed = opening.source != FrameId::TOP;
        let cut = self
            .own(|own| framed && own.policy != Policy::UnsafeNone && own.origin != opening.origin)
            .unwrap_or(true);
        if cut {
            window.name.clear();
        }
        if opening.opener && !cut {
            let id = self.id.get();
            window.opener = self.group.table().number(id, opening.source);
            if let Some((group, policy)) = self.own(|own| (own.group, own.policy)) {
                window.group = group;
                window.policy = policy;
            }
            window.origin.clone_from(&opening.origin);
            window.url = Some(crate::page::about_blank());
        }
        self.group.sit(window)
    }

    /// The number by which other pages know the frame `frame` of this page.
    pub(crate) fn number(&self, frame: FrameId) -> Option<u32> {
        self.group.table().number(self.id.get(), frame)
    }

    /// `number` for this page: the number of its own frame if it means one.
    fn to_own(&self, number: u32) -> u32 {
        match self.group.table().frames.get(&number) {
            Some(&(id, frame)) if id == self.id.get() => frame.number(),
            _ => number,
        }
    }

    /// True if the window or frame of another page is there.
    pub(crate) fn alive(&self, number: u32) -> bool {
        self.group.table().frames.contains_key(&number)
    }

    /// True after `close()` of the window of `number`, or of this one.
    pub(crate) fn closing(&self, number: Option<u32>) -> bool {
        match number {
            Some(number) => {
                let table = self.group.table();
                table.window(number).is_some_and(|window| window.closing)
            }
            None => self.own(|own| own.closing).unwrap_or(false),
        }
    }

    /// The top level of the page of `number`.
    pub(crate) fn top(&self, number: u32) -> Option<u32> {
        let mut table = self.group.table();
        let &(id, _) = table.frames.get(&number)?;
        table.number(id, FrameId::TOP)
    }

    /// The opener of the top level `number`, or of this page, as a number for this
    /// page.
    pub(crate) fn opener(&self, number: Option<u32>) -> Option<u32> {
        let opener = {
            let table = self.group.table();
            let window = match number {
                Some(number) if table.frames.get(&number)?.1 != FrameId::TOP => return None,
                Some(number) => table.window(number),
                None => table.windows.get(&self.id.get()),
            };
            let opener = window?.opener?;
            table.frames.contains_key(&opener).then_some(opener)?
        };
        Some(self.to_own(opener))
    }

    /// `opener = null`.
    pub(crate) fn disown(&self, number: Option<u32>) {
        match number {
            Some(number) => {
                if let Some(window) = self.group.table().window_mut(number) {
                    window.opener = None;
                }
            }
            None => {
                self.change(|own| own.opener = None);
            }
        }
    }

    /// The other window named `name` that a document of this page reaches: one of the
    /// browsing context group that it may navigate ([`Table::reaches`]).
    pub(crate) fn find(&self, asking: Asking<'_>, name: &str) -> Option<u32> {
        if name.is_empty() {
            return None;
        }
        let mut table = self.group.table();
        let own = self.id.get();
        let group = table.windows.get(&own)?.group;
        let mut found: Vec<u32> = table
            .windows
            .iter()
            .filter(|&(&id, window)| {
                id != own
                    && window.group == group
                    && window.name == name
                    && !window.closing
                    && table.reaches(own, asking, (id, FrameId::TOP))
            })
            .map(|(&id, _)| id)
            .collect();
        found.sort_unstable();
        table.number(*found.first()?, FrameId::TOP)
    }

    /// `open()` of an existing window makes the caller its opener (measured), if the caller
    /// may navigate it.
    pub(crate) fn adopt(&self, number: u32, asking: Asking<'_>) {
        if !self.may_navigate(asking, number) {
            return;
        }
        let mut table = self.group.table();
        let opener = table.number(self.id.get(), asking.source);
        if let (Some(window), Some(_)) = (table.window_mut(number), opener) {
            window.opener = opener;
        }
    }

    /// True if the document that asks may navigate the frame `number`
    /// ([`Table::reaches`]).
    pub(crate) fn may_navigate(&self, asking: Asking<'_>, number: u32) -> bool {
        let table = self.group.table();
        let target = table.frames.get(&number);
        target.is_some_and(|&target| table.reaches(self.id.get(), asking, target))
    }

    /// The URL and the name of the top level `number`, if its document has the origin
    /// `origin`.
    pub(crate) fn same_origin_window(&self, number: u32, origin: &Origin) -> Option<(Url, String)> {
        let table = self.group.table();
        if table.frames.get(&number)?.1 != FrameId::TOP {
            return None;
        }
        let window = table.window(number)?;
        if window.origin.as_ref() != Some(origin) {
            return None;
        }
        Some((window.url.clone()?, window.name.clone()))
    }

    /// Leaves `message` of the frame `source` for the window `number`.
    pub(crate) fn send(&self, number: u32, source: FrameId, mut message: WindowMessage) {
        // The receiver knows the sender by its number.
        let Some(from) = self.number(source) else {
            return;
        };
        self.group.leave(number, |window, frame| {
            if message.enter(&window.room, from) {
                window.waiting.messages.push_back((frame, message));
            }
        });
    }

    /// Asks the page of the window `number` to navigate. Only the last navigation of a
    /// frame counts.
    pub(crate) fn navigate(&self, number: u32, navigation: RemoteNavigation) -> bool {
        self.group.leave(number, |window, frame| {
            let waiting = &mut window.waiting.navigations;
            waiting.retain(|(other, _)| *other != frame);
            waiting.push((frame, navigation));
        })
    }

    /// `close()` of the window `number`, or of this page: only one that a page opened.
    /// Measured in Chrome 159: a document closes the windows that it may navigate, and a
    /// frame closes its own page only with the origin of the page.
    pub(crate) fn close(&self, number: Option<u32>, asking: Asking<'_>) {
        let allowed = if let Some(number) = number {
            self.may_navigate(asking, number)
        } else {
            let source = asking.frames.get(asking.source);
            let origin = source.and_then(|frame| frame.origin.as_ref());
            asking.source == FrameId::TOP
                || (origin.is_some() && origin == asking.frames.top_origin())
        };
        if !allowed {
            log::info!("{}: not closing a window of another origin", asking.source);
            return;
        }
        let Some(number) = number.or_else(|| self.number(FrameId::TOP)) else {
            return;
        };
        self.group.leave(number, |window, frame| {
            if frame != FrameId::TOP {
                return;
            }
            if window.by_content {
                window.closing = true;
            } else {
                log::info!("scripts may close only the windows that they opened");
            }
        });
    }

    /// The window `number`, or this page, comes to the front.
    pub(crate) fn focus(&self, number: Option<u32>) {
        if let Some(number) = number.or_else(|| self.number(FrameId::TOP)) {
            self.group.leave(number, |window, _| window.focus = true);
        }
    }

    /// True if a script closed this page.
    pub(crate) fn wants_close(&self) -> bool {
        self.closing(None)
    }

    /// True if a page asked for this one to come to the front since the last call.
    pub(crate) fn take_focus(&self) -> bool {
        self.change(|own| std::mem::take(&mut own.focus))
            .unwrap_or(false)
    }

    /// True if something waits for this page.
    pub(crate) fn has_waiting(&self) -> bool {
        self.own(|own| !own.waiting.messages.is_empty() || !own.waiting.navigations.is_empty())
            .unwrap_or(false)
    }

    /// True if messages of other pages wait here or in the queues of the documents.
    pub(crate) fn has_messages(&self) -> bool {
        self.own(|own| own.room.is_in_use()).unwrap_or(false)
    }

    pub(crate) fn take_waiting(&self) -> Waiting {
        self.change(|own| std::mem::take(&mut own.waiting))
            .unwrap_or_default()
    }

    pub(crate) fn name(&self) -> String {
        self.own(|own| own.name.clone()).unwrap_or_default()
    }

    pub(crate) fn set_name(&self, name: &str) {
        self.change(|own| name.clone_into(&mut own.name));
    }

    /// True while the page has the initial `about:blank` document of a new window.
    pub(crate) fn is_initial(&self) -> bool {
        self.own(|own| own.initial).unwrap_or(false)
    }

    /// The URL of the document changed without a load, or it may have.
    pub(crate) fn note_url(&self, url: &Url) {
        if self.own(|own| own.url.as_ref() != Some(url)) == Some(true) {
            self.change(|own| own.url = Some(url.clone()));
        }
    }

    /// The frame `frame` is gone.
    pub(crate) fn forget_frame(&self, frame: FrameId) {
        let mut table = self.group.table();
        let window = table.windows.get_mut(&self.id.get());
        if let Some(number) = window.and_then(|own| own.numbers.remove(&frame)) {
            table.frames.remove(&number);
        }
    }

    /// The page has a new top-level document, from `url` with `origin` and `policy`.
    /// Returns true if it left its browsing context group: it has no opener and no name,
    /// and the pages that knew it see a closed window. `by_user`: the user went to another
    /// site in the browser (the address field, a bookmark), which cuts the pair too, so that
    /// a page that opened the window long ago does not navigate what the user has there.
    pub(crate) fn commit(&self, url: &Url, origin: &Origin, policy: Policy, by_user: bool) -> bool {
        // The policy of `about:blank` is that of its creator.
        let blank = is_about_blank(url);
        let switches = self
            .own(|own| {
                let old = (own.policy, own.origin.as_ref());
                // Nobody knows a new tab.
                (by_user && !(own.initial && own.opener.is_none()))
                    || (!blank && Policy::switches(own.initial, old, (policy, origin)))
            })
            .unwrap_or(false);
        if switches {
            log::info!("the page leaves the windows that it knew");
            let (by_content, wake) = self
                .own(|own| (own.by_content, own.wake.clone()))
                .unwrap_or_default();
            let old = self.id.get();
            let new = Window {
                by_content,
                wake,
                ..Window::default()
            };
            self.id.set(self.group.table().add(new));
            self.group.end(old);
        }
        self.change(|own| {
            own.url = Some(url.clone());
            own.origin = Some(origin.clone());
            if !blank {
                own.policy = policy;
                own.initial = false;
            }
        });
        switches
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn the_policy_of_a_response() {
        let of = |address: &str, values: &[&str]| {
            let headers = values
                .iter()
                .map(|v| ("Cross-Origin-Opener-Policy", *v))
                .collect();
            Policy::of_response(&url(address), &headers)
        };
        assert_eq!(of("https://a.test/", &["same-origin"]), Policy::SameOrigin);
        assert_eq!(
            of(
                "https://a.test/",
                &[" same-origin-allow-popups; report-to=\"x\""]
            ),
            Policy::SameOriginAllowPopups
        );
        assert_eq!(of("https://a.test/", &["Same-Origin"]), Policy::UnsafeNone);
        assert_eq!(of("https://a.test/", &[]), Policy::UnsafeNone);
        assert_eq!(
            of("https://a.test/", &["same-origin", "same-origin"]),
            Policy::UnsafeNone,
            "two items are no item"
        );
        assert_eq!(of("http://a.test/", &["same-origin"]), Policy::UnsafeNone);
    }

    /// The pairs that were measured in Chrome 159: the policy of the opener, that of
    /// the popup, their origins equal, and whether the pair is cut.
    #[test]
    fn policies_cut_the_pair() {
        use Policy::{NoopenerAllowPopups as Nap, SameOrigin as So, SameOriginAllowPopups as Soap};
        let open = Policy::UnsafeNone;
        let (a, b) = (
            url("https://a.test/").origin(),
            url("https://b.test/").origin(),
        );
        for (opener, popup, same, cut) in [
            (open, So, false, true),
            (open, Soap, false, true),
            (Soap, open, false, false),
            (So, open, false, true),
            (So, So, true, false),
            (So, So, false, true),
            (Soap, Soap, true, false),
            (Soap, So, true, true),
            (So, open, true, true),
            (open, Nap, false, true),
            (Nap, open, false, false),
            (open, open, false, false),
        ] {
            let new = if same { &a } else { &b };
            assert_eq!(
                Policy::switches(true, (opener, Some(&a)), (popup, new)),
                cut,
                "{opener:?} {popup:?} {same}"
            );
        }
    }

    #[test]
    fn a_window_ends_with_its_seat() {
        let group = WindowGroup::default();
        let main = group.seat();
        let popup = main.open(&Opening {
            source: FrameId::TOP,
            origin: Some(url("https://a.test/").origin()),
            opener: true,
            name: "n",
        });
        let number = popup.number(FrameId::TOP).unwrap();
        assert!(main.alive(number));
        let frames = Frames::new();
        let asking = Asking {
            frames: &frames,
            source: FrameId::TOP,
        };
        assert_eq!(main.find(asking, "n"), Some(number));
        assert_eq!(popup.opener(None), main.number(FrameId::TOP));
        assert_eq!(main.opener(Some(number)), Some(FrameId::TOP.number()));
        drop(popup);
        assert!(!main.alive(number));
        assert_eq!(main.find(asking, "n"), None);
        assert_eq!(group.len(), 1);
        assert_eq!(group.table().frames.len(), 1, "the opener's own number");
        drop(main);
        assert!(group.is_empty() && group.table().frames.is_empty());
    }
}
