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
//! A sandboxed frame needs `allow-popups-to-escape-sandbox` too: a new window
//! cannot have the flags of the frame that opened it yet, and a window without
//! them would be a way out of the sandbox.
//!
//! Limit: the pages of two tabs are separate, so a new window has no
//! `window.opener` and `window.open()` returns `null` (as with `noopener`). A
//! name is not kept: the same name opens another window.

use swb_net::Url;

use super::{HistoryHandling, Page, is_loadable};
use crate::frames::FrameId;
use crate::history::PostData;
use crate::hit_test::LinkTarget;
use crate::referrer::Initiator;

/// The most windows that wait for the front end. More are dropped.
const MAX_NEW_WINDOWS: usize = 16;

/// A window that the page asked for ([`Page::take_new_windows`]).
#[derive(Clone, Debug)]
pub struct NewWindow {
    url: Url,
    post: Option<PostData>,
    initiator: Option<Initiator>,
    /// The opener is in a sandbox without `allow-downloads`.
    no_file: bool,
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

    /// Loads a window that another page asked for in this (new) page.
    pub fn load_new_window(&mut self, window: NewWindow) {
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
        let foreground = match click {
            Some(Click::NewWindow { foreground }) => foreground,
            _ if self.names_new_context(target.name.as_deref()) => true,
            _ => return None,
        };
        let by_user = (click.is_some() && !by_script)
            || self
                .frames
                .has_transient_activation(source, self.clock.now());
        if by_user {
            self.frames.activations.consume();
        }
        Some(by_user && self.ask_new_window(source, (url, post), target.policy, foreground))
    }

    /// `window.open(url)` of the document of `source`, after the task. The
    /// binding checked and consumed the activation of the user.
    pub(super) fn script_opens_window(
        &mut self,
        source: FrameId,
        url: &Url,
        policy: Option<swb_net::ReferrerPolicy>,
    ) -> bool {
        self.new_windows.enabled && self.ask_new_window(source, (url, None), policy, true)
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
        foreground: bool,
    ) -> bool {
        let Some(mut window) = self.new_window(source, url, post, foreground) else {
            return false;
        };
        if self.new_windows.asked.len() >= MAX_NEW_WINDOWS {
            log::warn!("too many new windows: not opening another");
            return false;
        }
        window.initiator = window.initiator.map(|i| i.with_policy(policy));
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
        if !sandbox.popups_allowed() || !sandbox.popups_escape() {
            log::info!("{source}: not opening a window from the sandbox");
            return None;
        }
        let allowed = if source == FrameId::TOP {
            self.may_load_subresource(url)
        } else {
            self.doc_of(source).is_some_and(|d| d.may_load(url))
        };
        if !is_loadable(url) || !allowed {
            log::info!("{source}: not opening a window for a {}: URL", url.scheme());
            return None;
        }
        Some(NewWindow {
            url: url.clone(),
            post: post.cloned(),
            initiator: self.initiator_of(source),
            no_file: !sandbox.downloads_allowed(),
            foreground,
        })
    }
}
