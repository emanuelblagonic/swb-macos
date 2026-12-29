//! Navigation by the user's input in documents with frames (ADR 0031
//! sections 2, 3 and 8): a link or a form of a document
//! navigates the browsing context that its `target` names (HTML "rules for
//! choosing a navigable",
//! <https://html.spec.whatwg.org/multipage/document-sequences.html#the-rules-for-choosing-a-navigable>):
//! the document's own frame (`_self`, no target), the parent (`_parent`), the
//! top level (`_top`), or the frame that has the name.
//!
//! A `_blank` target or a name that no frame has opens a new window if the
//! front end has tabs (`new_window.rs`). Without tabs nothing new opens: the
//! navigation goes to the frame of the document that asked
//! (Chromium opens a new tab and leaves the frame as it is). A sandboxed
//! frame without
//! `allow-popups` does nothing (measured). A name is compared exactly; the
//! keywords without ASCII case (measured). The rule that a document may
//! navigate a frame is in [`crate::frames::Frames::may_navigate`]: a cross-origin
//! frame navigates the top level after a user's activation of that frame (measured,
//! cases `activation-xo-*`; ADR 0031 section 3). A navigation of a frame replaces its
//! entry in the session history (ADR 0031 section 2); one to a fragment of the
//! frame's own document scrolls it.

use swb_net::Url;

use super::{HistoryHandling, Page, is_loadable, strip_fragment};
use crate::frames::{FrameId, FrameTarget, Sandbox};
use crate::history::PostData;
use crate::hit_test::LinkTarget;
use crate::referrer::Initiator;

/// A navigation that a link or form asked for.
#[derive(Clone, Debug)]
pub(super) struct FrameNavigation {
    /// The frame whose document has the link or form.
    pub(super) source: FrameId,
    pub(super) url: Url,
    /// The body of a `POST` submission.
    pub(super) post: Option<PostData>,
    /// The `target` that the link or form asks for.
    pub(super) target: LinkTarget,
    /// True for the request of a script (`a.click()`, `form.submit()`): the
    /// `by-user-activation` token of a sandbox does not count.
    pub(super) by_script: bool,
    /// True if the user asked, not a script of the page's own document, whose
    /// requests have `by_script` false too.
    pub(super) by_user: bool,
    /// The user's click that follows the link, if one runs.
    pub(super) click: Option<super::new_window::Click>,
}

/// The browsing context that a navigation goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Chosen {
    /// This frame ([`FrameId::TOP`]: the page's own document).
    Frame(FrameId),
    /// The navigation does not happen.
    Refused,
}

impl Page {
    /// A link followed or a form submitted by the user (or by a script's
    /// `click()`) in the active document, with the `target` that it asks
    /// for. In the page's own document it navigates now; in a frame's
    /// document it waits until the frame's document is back in its place
    /// ([`Page::run_deferred_navigations`]). Returns true if the
    /// navigation was started (or, in a frame, will be tried).
    pub(super) fn navigate_from_input(
        &mut self,
        url: Url,
        post: Option<PostData>,
        target: LinkTarget,
    ) -> bool {
        self.navigate_from_document(url, post, target, true)
    }

    /// [`Page::navigate_from_input`], also for a script of the page's own
    /// document (`by_user` false).
    pub(super) fn navigate_from_document(
        &mut self,
        url: Url,
        post: Option<PostData>,
        target: LinkTarget,
        by_user: bool,
    ) -> bool {
        // A modified click on a `javascript:` link is for a new browsing context,
        // and runs nothing here (measured, ADR 0028).
        let modifiers = self.input.modifiers;
        let middle = matches!(
            self.current_click(),
            Some(super::new_window::Click::NewWindow { .. })
        );
        if url.scheme() == "javascript"
            && (modifiers.ctrl || modifiers.shift || modifiers.meta || middle)
        {
            return false;
        }
        let navigation = FrameNavigation {
            source: self.active_frame,
            url,
            post,
            target,
            by_script: false,
            by_user,
            click: self.current_click(),
        };
        if self.active_frame == FrameId::TOP {
            return self.navigate_as_asked(navigation);
        }
        self.deferred_navigations.push(navigation);
        true
    }

    /// Carries out the navigations that the input in a frame asked for.
    pub(super) fn run_deferred_navigations(&mut self) {
        if self.active_frame != FrameId::TOP {
            return;
        }
        for navigation in std::mem::take(&mut self.deferred_navigations) {
            self.navigate_as_asked(navigation);
        }
    }

    /// Navigates as the link or form asks (see the module documentation).
    pub(super) fn navigate_as_asked(&mut self, navigation: FrameNavigation) -> bool {
        let FrameNavigation {
            source,
            url,
            post,
            target,
            by_script,
            by_user,
            click,
        } = navigation;
        if let Some(opened) =
            self.navigate_new_window(source, (&url, post.as_ref()), &target, (click, by_script))
        {
            return opened;
        }
        let LinkTarget {
            name: target,
            policy,
            opener: _,
        } = target;
        let allows = if by_script {
            Sandbox::script_top_navigation_allowed
        } else {
            Sandbox::top_navigation_allowed
        };
        if url.scheme() == "javascript" && self.agents.enabled {
            return self.run_javascript_link(source, &url, target.as_deref(), allows);
        }
        let Chosen::Frame(chosen) = self.choose_navigable(source, target.as_deref(), allows) else {
            return false;
        };
        let initiator = self
            .initiator_of(source)
            .map(|initiator| initiator.with_policy(policy));
        if chosen == FrameId::TOP {
            let started = self.navigate_top_as(&url, post, initiator);
            if started {
                self.check_file_source(source);
            }
            return started;
        }
        if by_user {
            // What the user asks for in a frame is no part of the reload or the
            // traversal of the page, whose `load` may never come.
            self.loader.set_cache_mode(swb_net::CacheMode::Default);
        }
        // `Sec-Fetch-User`: the link or form was used by the user, or the document that
        // navigates has a transient activation (a script's `click()` after the user's click).
        let activated = !by_script
            || self
                .frames
                .has_transient_activation(source, self.clock.now());
        self.navigate_frame_as(chosen, url, post, initiator, activated)
    }

    /// A `javascript:` link or form in a frame without a realm: one with a realm
    /// runs it in its runtime. The frame had no sign of a script in its bytes,
    /// because the URL parser removes tabs and the HTML parser decodes character
    /// references (measured, case `javascript-link-hidden-in-frame`). It runs in
    /// the frame that the target names, under the rules of `may_navigate`, if that
    /// frame has the origin of the source (HTML "navigate to a javascript: URL";
    /// measured, cases `javascript-link-origin-of-source` and
    /// `javascript-link-origin-of-child`). A target for a new
    /// browsing context and a source in a sandbox without `allow-scripts` run nothing
    /// (measured, also with `allow-top-navigation` and the top as the target). True
    /// if it runs.
    fn run_javascript_link(
        &mut self,
        source: FrameId,
        url: &Url,
        target: Option<&str>,
        allows: fn(Sandbox) -> bool,
    ) -> bool {
        if !self.sandbox_of(source).scripts_allowed() || self.names_new_context(target) {
            return false;
        }
        let Chosen::Frame(chosen) = self.choose_navigable(source, target, allows) else {
            return false;
        };
        let same_origin = match (self.frames.get(source), self.frames.get(chosen)) {
            (Some(a), Some(b)) => a.origin.is_some() && a.origin == b.origin,
            _ => false,
        };
        if !same_origin {
            log::info!("{source}: a javascript: URL for {chosen}, another origin: not running it");
            return false;
        }
        if chosen == FrameId::TOP {
            self.run_task(|script| script.queue_javascript_url(url.as_str()));
        } else {
            self.run_frame_javascript_url(chosen, url.as_str());
        }
        true
    }

    /// True if the `target` of a link asks for a new browsing context: `_blank`,
    /// or a name that no frame has.
    pub(super) fn names_new_context(&self, target: Option<&str>) -> bool {
        let name = target.map_or("", str::trim);
        let own = ["", "_self", "_top", "_parent"]
            .iter()
            .any(|n| name.eq_ignore_ascii_case(n));
        !own && (name.eq_ignore_ascii_case("_blank")
            || !self
                .frames
                .tree_order()
                .into_iter()
                .skip(1)
                .any(|id| self.frames.get(id).is_some_and(|f| f.name == name)))
    }

    /// A navigation of the top-level document by a link or form.
    fn navigate_top_as(
        &mut self,
        url: &Url,
        post: Option<PostData>,
        initiator: Option<Initiator>,
    ) -> bool {
        let Some(post) = post else {
            return self.follow_link_as(url.clone(), initiator);
        };
        if !is_loadable(url) || !self.may_load_subresource(url) {
            log::warn!("not allowed to submit a form to {url}");
            return false;
        }
        self.start_navigation(
            url.clone(),
            Some(post),
            HistoryHandling::Push,
            None,
            initiator,
        );
        true
    }

    /// A navigation of frame `id` by a link or form: to a fragment of its
    /// document it scrolls, else the frame loads the URL (a `POST` with its
    /// body). `activated`: the user started it (`Sec-Fetch-User`).
    pub(super) fn navigate_frame_as(
        &mut self,
        id: FrameId,
        url: Url,
        post: Option<PostData>,
        initiator: Option<Initiator>,
        activated: bool,
    ) -> bool {
        if !is_loadable(&url) {
            log::info!("{id}: ignoring a link with the scheme {}:", url.scheme());
            return false;
        }
        let same_document = post.is_none()
            && url.fragment().is_some()
            && self
                .doc_of(id)
                .is_some_and(|d| strip_fragment(d.url()) == strip_fragment(&url));
        if same_document {
            return self.navigate_frame_to_fragment(id, url);
        }
        self.frame_user_activated = activated;
        self.navigate_frame_with(id, FrameTarget::Url(url), post, initiator);
        true
    }

    /// HTML "navigate to a fragment" in frame `id`: the document's URL gets
    /// the fragment, the viewport scrolls to the element, and `:target` and
    /// the focus follow. The session history keeps one entry for the frame.
    fn navigate_frame_to_fragment(&mut self, id: FrameId, url: Url) -> bool {
        let Some(fragment) = url.fragment().map(str::to_owned) else {
            return false;
        };
        self.in_frame(id, |p| {
            if let Some(doc) = p.doc.as_deref_mut() {
                doc.set_url(url);
            }
            let target = p.set_target(Some(&fragment));
            p.scroll_to_fragment(&fragment);
            p.focus_fragment_target(target);
        })
        .is_some()
    }

    /// The browsing context that a navigation of `source` with the `target`
    /// name goes to.
    fn choose_navigable(
        &self,
        source: FrameId,
        target: Option<&str>,
        allows: fn(Sandbox) -> bool,
    ) -> Chosen {
        let name = target.map_or("", str::trim);
        let parent = self.frames.get(source).and_then(|f| f.parent);
        let chosen = if name.is_empty() || name.eq_ignore_ascii_case("_self") {
            source
        } else if name.eq_ignore_ascii_case("_top") {
            FrameId::TOP
        } else if name.eq_ignore_ascii_case("_parent") {
            parent.unwrap_or(source)
        } else if name.eq_ignore_ascii_case("_blank") {
            return self.new_context_for(source);
        } else {
            return self.frame_named(source, name, allows);
        };
        if self.frames.may_navigate(source, chosen, allows) {
            Chosen::Frame(chosen)
        } else {
            log::info!("{source}: not allowed to navigate {chosen} (target {name:?})");
            Chosen::Refused
        }
    }

    /// The first frame, in tree order, that has the `name` and that `source`
    /// may navigate (measured, case `input-target-name-first-refused`); if
    /// no frame has the name, as for a new browsing context.
    fn frame_named(&self, source: FrameId, name: &str, allows: fn(Sandbox) -> bool) -> Chosen {
        let named: Vec<FrameId> = self
            .frames
            .tree_order()
            .into_iter()
            .skip(1)
            .filter(|&id| self.frames.get(id).is_some_and(|f| f.name == name))
            .collect();
        if named.is_empty() {
            return self.new_context_for(source);
        }
        if let Some(&id) = named
            .iter()
            .find(|&&id| self.frames.may_navigate(source, id, allows))
        {
            Chosen::Frame(id)
        } else {
            log::info!("{source}: not allowed to navigate the frame named {name:?}");
            Chosen::Refused
        }
    }

    /// A link or form of `source` asks for a new browsing context in
    /// a front end without tabs: the navigation goes to `source`. A sandbox without
    /// `allow-popups` opens nothing (measured, case `input-target-sb-blank`).
    fn new_context_for(&self, source: FrameId) -> Chosen {
        if self.sandbox_of(source).popups_allowed() {
            Chosen::Frame(source)
        } else {
            log::info!("{source}: the sandbox has no `allow-popups`: not navigating");
            Chosen::Refused
        }
    }

    /// The document of `source` started the pending navigation of the page: it saves
    /// no file if the sandbox of `source` forbids it, or if the frame is gone.
    pub(super) fn check_file_source(&mut self, source: FrameId) {
        let allowed = source == FrameId::TOP
            || self
                .frame_sandbox(source)
                .is_some_and(Sandbox::downloads_allowed);
        if !allowed {
            self.forbid_file();
        }
    }

    /// The sandboxing flags of frame `id` (none for the page's own document).
    pub(super) fn sandbox_of(&self, id: FrameId) -> Sandbox {
        self.frame_sandbox(id).unwrap_or_default()
    }
}
