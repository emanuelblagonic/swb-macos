//! New windows: links and forms that ask for a new browsing context, and
//! `window.open()`.
//!
//! A front end with tabs turns this on ([`Page::set_opens_windows`]) and takes
//! the windows that the page asked for ([`Page::take_new_windows`]) after its
//! calls into the page. Without it (headless runs, automation, a window with
//! one page) the navigation goes to the document that asked
//! (`frame_navigate.rs`), and `window.open()` opens nothing.
//!
//! What asks for a new window:
//!
//! - the target `_blank`, or a name that no frame has (HTML "rules for choosing
//!   a navigable",
//!   <https://html.spec.whatwg.org/multipage/document-sequences.html#the-rules-for-choosing-a-navigable>);
//! - a click on a link with Command (macOS) or Ctrl: behind the current one, or
//!   in front with Shift; a click with Shift alone: in front; a click with the
//!   middle button: behind;
//! - `window.open()`.
//!
//! Only the user opens windows: a script needs a transient activation, and a
//! new window consumes it, so one click opens one window.
//!
//! A sandboxed frame needs `allow-popups-to-escape-sandbox` too
//! (`crate::frames::may_open_windows`).
//!
//! *Windows that know each other* (ADR 0171). With [`Page::set_window_group`] each page
//! has a [`Seat`] in the hub of the front end (`crate::windows`). A new window gets its
//! seat when the script or the link asks for it, so `window.open()` can return its
//! proxy; the [`NewWindow`] carries the seat to the page of the new tab. What other pages
//! leave for this one (messages, navigations) it takes at its next turn. Without a group
//! a new window has no `opener` and `window.open()` returns `null`.

use std::rc::Rc;

use swb_net::Url;

use super::{HistoryHandling, Page, is_loadable};
use crate::frames::registry::{CrossOriginNavigation, ScriptWindow};
use crate::frames::{FrameId, may_open_windows};
use crate::history::PostData;
use crate::hit_test::LinkTarget;
use crate::referrer::Initiator;
use crate::windows::{Asking, Destination, Opening, RemoteNavigation, Seat, Waiting, WindowGroup};

/// The most windows that wait for the front end. More are dropped.
const MAX_NEW_WINDOWS: usize = 16;

/// A window that the page asked for ([`Page::take_new_windows`]).
///
/// The front end gives it to a page ([`Page::load_new_window`]) or drops it: for the page
/// that asked, the window is closed then.
#[derive(Debug)]
pub struct NewWindow {
    url: Url,
    post: Option<PostData>,
    initiator: Option<Initiator>,
    /// The opener is in a sandbox without `allow-downloads`.
    no_file: bool,
    /// Its place among the windows.
    seat: Option<Seat>,
    /// The new window goes in front of the page; else it opens behind it.
    pub foreground: bool,
}

impl NewWindow {
    /// The URL that the window loads.
    pub fn url(&self) -> &Url {
        &self.url
    }
}

/// The state of new windows of a page.
#[derive(Debug, Default)]
pub(super) struct NewWindows {
    enabled: bool,
    /// How a click that runs now (a call of the front end) opens a link:
    /// `None` outside of one.
    click: Option<Click>,
    asked: Vec<NewWindow>,
}

impl NewWindows {
    pub(super) fn are_enabled(&self) -> bool {
        self.enabled
    }
}

/// What a click of the user does with a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Click {
    /// The link's own target decides.
    Follow,
    /// A new window, in front or behind.
    NewWindow { foreground: bool },
}

impl Page {
    /// Says whether the front end opens new windows (tabs) for the page. Off
    /// by default.
    pub fn set_opens_windows(&mut self, enabled: bool) {
        self.new_windows.enabled = enabled;
    }

    /// The windows that the page asked for since the last call.
    pub fn take_new_windows(&mut self) -> Vec<NewWindow> {
        std::mem::take(&mut self.new_windows.asked)
    }

    /// The page knows the other pages of `group`: `window.opener`, the result of
    /// `window.open()`, and messages between them. Call it before the first navigation;
    /// the front end gives it with [`Page::set_opens_windows`].
    pub fn set_window_group(&mut self, group: &WindowGroup) {
        self.sit(group.seat());
    }

    fn sit(&mut self, seat: Seat) {
        seat.take_place(self.workers.waker());
        let seat = Rc::new(seat);
        self.registry.borrow_mut().seat = Some(Rc::clone(&seat));
        self.seat = Some(seat);
    }

    /// True if a script closed the window of this page: the front end closes the tab.
    pub fn wants_close(&self) -> bool {
        self.seat.as_ref().is_some_and(|seat| seat.wants_close())
    }

    /// True if a page asked for this one to come to the front since the last call.
    pub fn take_focus_request(&self) -> bool {
        self.seat.as_ref().is_some_and(|seat| seat.take_focus())
    }

    /// True if messages of other pages wait for the scripts of this one.
    pub fn has_window_messages(&self) -> bool {
        self.seat.as_ref().is_some_and(|seat| seat.has_messages())
    }

    /// Loads a window that another page asked for in this (new) page.
    pub fn load_new_window(&mut self, window: NewWindow) {
        if let Some(seat) = window.seat {
            self.frames.top_mut().name = seat.name();
            self.sit(seat);
        }
        self.start_navigation(
            window.url,
            window.post,
            HistoryHandling::Push,
            None,
            window.initiator,
        );
        if window.no_file {
            self.forbid_file();
        }
    }

    /// Runs `input`, a call with the user's click, and lets the links that it
    /// follows know its modifiers. `middle`: the middle button.
    pub(super) fn with_click<R>(&mut self, middle: bool, input: impl FnOnce(&mut Page) -> R) -> R {
        let modifiers = self.input.modifiers;
        let command = if cfg!(target_os = "macos") {
            modifiers.meta
        } else {
            modifiers.ctrl
        };
        let click = if command || middle {
            Click::NewWindow {
                foreground: modifiers.shift,
            }
        } else if modifiers.shift {
            Click::NewWindow { foreground: true }
        } else {
            Click::Follow
        };
        self.new_windows.click = self.new_windows.enabled.then_some(click);
        self.downloads.user_clicked();
        // What the click does counts from here on.
        if let Some(pending) = &mut self.pending {
            pending.by_user = false;
        }
        let result = input(self);
        self.new_windows.click = None;
        result
    }

    /// How the click that runs now opens a link.
    pub(super) fn current_click(&self) -> Option<Click> {
        self.new_windows.click
    }

    /// Follows the link at `node` for a click with the middle button: always a
    /// new window. Returns true if there was one.
    pub(super) fn middle_click(&mut self, node: swb_dom::NodeId) -> bool {
        self.new_windows.enabled && self.follow_link_around(node)
    }

    /// Opens a new window for a link or form of `source` if it asks for one.
    /// `None`: it does not, the navigation goes on in this page. `Some(false)`:
    /// it is refused.
    pub(super) fn navigate_new_window(
        &mut self,
        source: FrameId,
        (url, post): (&Url, Option<&PostData>),
        target: &LinkTarget,
        (click, by_script): (Option<Click>, bool),
    ) -> Option<bool> {
        if !self.new_windows.enabled || url.scheme() == "javascript" {
            return None;
        }
        let (foreground, name) = match click {
            Some(Click::NewWindow { foreground }) => (foreground, None),
            _ if self.names_new_context(target.name.as_deref()) => (true, target.name.as_deref()),
            _ => return None,
        };
        // As `names_new_context` reads it.
        let name = name.map_or("", str::trim);
        let name = if name.eq_ignore_ascii_case("_blank") {
            ""
        } else {
            name
        };
        if let Some(done) = self.navigate_named_window(source, (url, post), target, name) {
            return Some(done);
        }
        let by_user = (click.is_some() && !by_script)
            || self
                .frames
                .has_transient_activation(source, self.clock.now());
        if by_user {
            self.frames.activations.consume();
        }
        let opener = target.opener.unwrap_or(!name.is_empty())
            && !matches!(click, Some(Click::NewWindow { .. }));
        let sandbox = self.sandbox_of(source);
        let origin = self.frames.get(source).and_then(|f| f.origin.clone());
        let seat = self
            .seat
            .as_ref()
            .filter(|_| by_user && may_open_windows(sandbox));
        let seat = seat.map(|seat| {
            seat.open(&Opening {
                source,
                origin,
                opener,
                name,
            })
        });
        Some(by_user && self.ask_new_window(source, (url, post), target.policy, (foreground, seat)))
    }

    /// A link or form of `source` for a window that this page knows by its name. `None`
    /// if there is none.
    fn navigate_named_window(
        &mut self,
        source: FrameId,
        (url, post): (&Url, Option<&PostData>),
        target: &LinkTarget,
        name: &str,
    ) -> Option<bool> {
        let seat = Rc::clone(self.seat.as_ref()?);
        let sandbox = self.sandbox_of(source);
        let asking = Asking {
            frames: &self.frames,
            source,
        };
        let number = seat.find(asking, name)?;
        if !may_open_windows(sandbox) || !self.may_open(source, url) {
            return Some(false);
        }
        let initiator = self.initiator_of(source);
        seat.navigate(
            number,
            RemoteNavigation {
                what: Destination::Url(url.clone(), post.cloned(), false),
                initiator: initiator.map(|i| i.with_policy(target.policy)),
                no_file: !sandbox.downloads_allowed(),
            },
        );
        if target.opener != Some(false) {
            seat.adopt(number, asking);
        }
        let now = self.clock.now();
        // Only the user's click, or a script that did not use the activation for it yet.
        if self.current_click().is_some()
            || (self.frames.has_transient_activation(source, now) && self.frames.take_focus(source))
        {
            seat.focus(Some(number));
        }
        Some(true)
    }

    /// A script navigates the window `number` of another page through its `Location`, or
    /// with `window.open()` and its name.
    pub(super) fn navigate_other_window(&mut self, number: u32, asked: CrossOriginNavigation) {
        let Some(seat) = self.seat.clone() else {
            return;
        };
        if !self.may_open(asked.source, &asked.url) {
            return;
        }
        seat.navigate(
            number,
            RemoteNavigation {
                what: Destination::Url(asked.url, None, asked.replace),
                initiator: self.initiator_of(asked.source),
                no_file: !self.sandbox_of(asked.source).downloads_allowed(),
            },
        );
    }

    /// True if another page left something for this one.
    pub(super) fn has_window_mail(&self) -> bool {
        self.seat.as_ref().is_some_and(|seat| seat.has_waiting())
    }

    /// The top-level document may have another URL than at the last turn
    /// (`history.pushState()`): the pages of its origin can read it.
    pub(super) fn note_window_url(&self) {
        if let (Some(seat), Some(doc)) = (&self.seat, &self.doc) {
            seat.note_url(doc.url());
        }
    }

    /// Takes what other pages left for this one: the messages become tasks of the
    /// documents, and the last navigation starts. A message for a frame without a
    /// document in a runtime goes.
    pub(super) fn take_window_mail(&mut self) {
        if !self.has_window_mail() {
            return;
        }
        let Some(seat) = &self.seat else {
            return;
        };
        let Waiting {
            messages,
            navigations,
        } = seat.take_waiting();
        for (frame, message) in messages {
            if let Some((runtime, key)) = self.frame_runtime_mut(frame) {
                runtime.receive_window_message(key, message);
            }
        }
        for (frame, navigation) in navigations {
            self.navigate_for_window(frame, navigation);
        }
    }

    /// Another page navigates the frame `id` of this one.
    fn navigate_for_window(&mut self, id: FrameId, navigation: RemoteNavigation) {
        let RemoteNavigation {
            what,
            initiator,
            no_file,
        } = navigation;
        if id == FrameId::TOP && self.user_navigates() {
            log::info!("ignoring another page's navigation: the user goes to another page");
            return;
        }
        let (url, post, replace) = match what {
            Destination::Reload if id == FrameId::TOP => return self.reload_by_script(),
            Destination::Reload => return,
            Destination::Url(url, post, replace) => (url, post, replace),
        };
        log::info!("another page navigates {id}: {url}");
        if id != FrameId::TOP {
            self.navigate_frame_by_location(id, url, initiator);
            return;
        }
        // The first document of a window takes the place of its `about:blank`.
        let initial = self.seat.as_ref().is_some_and(|seat| seat.is_initial());
        let same_document = post.is_none()
            && url.fragment().is_some()
            && self
                .doc
                .as_ref()
                .is_some_and(|d| super::strip_fragment(d.url()) == super::strip_fragment(&url));
        if same_document {
            self.location_navigate(url, replace);
            return;
        }
        let handling = if replace || initial {
            HistoryHandling::Replace
        } else {
            HistoryHandling::Push
        };
        self.start_navigation(url, post, handling, None, initiator);
        if no_file {
            self.forbid_file();
        }
    }

    /// `window.open()` of a new window, after the task. The binding checked and consumed
    /// the activation of the user.
    pub(super) fn script_opens_window(&mut self, window: ScriptWindow) -> bool {
        let ScriptWindow {
            source,
            url,
            policy,
            seat,
        } = window;
        self.new_windows.enabled && self.ask_new_window(source, (&url, None), policy, (true, seat))
    }

    /// The link under the pointer as a new window behind the page, for the
    /// browser's context menu: `None` if there is no link or the document may not
    /// open it.
    pub fn hovered_link_window(&mut self) -> Option<NewWindow> {
        let url = self.input.hovered_link.clone()?;
        let source = self.route_at(self.input.pointer?).last().frame;
        self.new_window(source, &url, None, false)
    }

    fn ask_new_window(
        &mut self,
        source: FrameId,
        (url, post): (&Url, Option<&PostData>),
        policy: Option<swb_net::ReferrerPolicy>,
        (foreground, seat): (bool, Option<Seat>),
    ) -> bool {
        let Some(mut window) = self.new_window(source, url, post, foreground) else {
            return false;
        };
        if self.new_windows.asked.len() >= MAX_NEW_WINDOWS {
            log::warn!("too many new windows: not opening another");
            return false;
        }
        window.initiator = window.initiator.map(|i| i.with_policy(policy));
        window.seat = seat;
        self.new_windows.asked.push(window);
        true
    }

    /// The window that the document of `source` opens with `url`, or `None` if it
    /// may not.
    fn new_window(
        &self,
        source: FrameId,
        url: &Url,
        post: Option<&PostData>,
        foreground: bool,
    ) -> Option<NewWindow> {
        let sandbox = self.sandbox_of(source);
        if !may_open_windows(sandbox) {
            log::info!("{source}: not opening a window from the sandbox");
            return None;
        }
        if !self.may_open(source, url) {
            return None;
        }
        Some(NewWindow {
            url: url.clone(),
            post: post.cloned(),
            initiator: self.initiator_of(source),
            no_file: !sandbox.downloads_allowed(),
            seat: None,
            foreground,
        })
    }

    /// True if the document of `source` may show `url` in another window.
    fn may_open(&self, source: FrameId, url: &Url) -> bool {
        let allowed = if source == FrameId::TOP {
            self.may_load_subresource(url)
        } else {
            self.doc_of(source).is_some_and(|d| d.may_load(url))
        };
        if !is_loadable(url) || !allowed {
            log::info!("{source}: not opening a {}: URL in a window", url.scheme());
            return false;
        }
        true
    }
}
