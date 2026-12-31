//! What scripts ask of the engine for focus, links and forms (M8 feature
//! 6d1, [`swb_web::EngineHost`]).
//!
//! A script task has no page, so a navigation (`a.click()`,
//! `form.submit()`) waits: it is stored in [`ScriptRequests`], and the page
//! acts on it when the task ends ([`crate::Page`], `page/script.rs`). The
//! scroll into view of `focus()` waits too, but only until the next
//! geometry query of the task (`geometry.rs`). Focus changes the element
//! states at once; the restyle that `:focus` rules need waits for the next
//! flush (`styles_stale`), so a loop of 100,000 `focus()` calls does not
//! compute the styles 100,000 times. Whether an element can be focused
//! uses the styles of the last flush (`display` and `visibility`), not a
//! layout; after a DOM change, the styles of the element and its
//! ancestors only (feature 7a, [`DocumentState::query_element_style`]).

use crate::hit_test::LinkTarget;
use swb_dom::NodeId;
use swb_net::Url;
use swb_style::Display;

use super::DocumentState;
use crate::focus;
use crate::forms::encode::EntryValue;
use crate::forms::{
    FormContext, FormRequest, Forms, Submitter, entry_of, form_entries, form_submission_with,
};
use crate::hit_test::{download_name, link_target};
use swb_web::{FormDataEntry, FormDataValue};

/// A navigation that a script asked for.
#[derive(Clone, Debug)]
pub(crate) enum ScriptNavigation {
    /// Follow a hyperlink (a fragment of this document scrolls), into the
    /// browsing context that `target` names (without a name: this one).
    Link(Url, LinkTarget),
    /// Submit a form.
    Form(FormRequest),
    /// `location.href = url`, `assign()` (`replace` false) and `replace()`
    /// to a URL that is not a fragment of this document. `caller` is the frame of the
    /// document whose script asked.
    Location {
        url: Url,
        replace: bool,
        caller: u32,
    },
    /// `location.reload()`.
    Reload,
}

/// The requests of the scripts of one task that the page acts on when the
/// task ends.
#[derive(Clone, Debug, Default)]
pub(crate) struct ScriptRequests {
    /// The last navigation request of the task.
    pub(crate) navigation: Option<ScriptNavigation>,
    /// The element that `focus()` scrolls into view: the scroll happens at
    /// the next geometry query of the task (so scripts see it at once, as
    /// in Chromium) or when the task ends, whichever comes first, so that a
    /// loop of `focus()` calls does not lay out at each call.
    pub(crate) scroll_into_view: Option<NodeId>,
    /// An edit or a movement of the caret in editable content: the caret
    /// scrolls into view when the task ends.
    pub(crate) reveal_caret: bool,
    /// The text that `document.execCommand('copy')` and `('cut')` put on the
    /// clipboard: the text and the markup.
    pub(crate) clipboard: Option<(String, Option<String>)>,
    /// The changes of the session history that scripts made
    /// (`pushState()`, `replaceState()`, navigations to a fragment), in
    /// order; the page applies them before it acts on `navigation` and
    /// `traversal`.
    pub(crate) state_changes: Vec<super::history_api::StateChange>,
    /// The links with `download` that scripts clicked.
    pub(crate) downloads: Vec<LinkDownload>,
    /// The control that shows its picker: one for a task.
    pub(crate) picker: Option<NodeId>,
    /// The `history.go()`, `back()` and `forward()` calls of the task, in
    /// order (0 reloads; it is in the list at most once). At most
    /// [`MAX_PENDING_TRAVERSALS`]: later calls are dropped.
    pub(crate) traversals: Vec<i32>,
}

/// A link with a `download` attribute to follow.
#[derive(Clone, Debug)]
pub(crate) struct LinkDownload {
    pub(crate) url: Url,
    /// The value of the attribute: the name of the file, or empty.
    pub(crate) name: String,
    /// The browsing context for a link that navigates after all.
    pub(crate) target: LinkTarget,
    /// The bytes and the MIME type of a blob.
    pub(crate) content: Option<(Vec<u8>, String)>,
    /// The navigation that the task asked for before this click: it counts unless
    /// this link navigates.
    pub(crate) earlier: Option<ScriptNavigation>,
}

/// The most downloads of one task, and of one page without a new click.
pub(crate) const MAX_DOWNLOADS: usize = 10;

/// The most traversals of the session history that are waiting (in a task's
/// requests, and in the page's queue): a script that calls `back()`,
/// `forward()` and `go()` in a loop must not grow memory or keep the page
/// busy. Departure: Chromium throttles history calls by rate (not measured
/// further); swb drops the calls over this bound.
pub(crate) const MAX_PENDING_TRAVERSALS: usize = 64;

impl DocumentState {
    /// `window.open()`: a window opens if the user activated the page, and uses the
    /// activation up (HTML "consume user activation"), so a script opens at most one
    /// for each activation.
    pub(crate) fn script_may_open_window(&mut self, now: f64) -> bool {
        if self.retired || !self.activation_state(now).1 {
            log::info!("window.open() without a click or a key: not opening a window");
            return false;
        }
        self.activations.consume();
        true
    }

    /// The requests that scripts made since the last call.
    pub(crate) fn take_script_requests(&mut self) -> ScriptRequests {
        std::mem::take(&mut self.script_requests)
    }

    /// The scroll offset of the viewport.
    pub(crate) fn script_scroll_offset(&self) -> (f64, f64) {
        (f64::from(self.scroll.x), f64::from(self.scroll.y))
    }

    /// True if `node` is connected, focusable and rendered.
    pub(crate) fn script_can_focus(&mut self, node: NodeId) -> bool {
        self.process_changes();
        self.dom.element(node).is_some()
            && focus::is_focusable(&self.dom, node)
            && self.script_is_rendered(node)
    }

    /// True if the element `node` is connected and rendered for the focus:
    /// not in a closed `details`, no `display: none` on it or an ancestor,
    /// not `visibility: hidden` and not inert (a dialog takes the focus itself
    /// only then).
    pub(crate) fn script_is_rendered(&mut self, node: NodeId) -> bool {
        self.process_changes();
        if self.dom.element(node).is_none()
            || !self.dom.is_connected(node)
            || self.dom.in_closed_details_content(node)
        {
            return false;
        }
        // The styles of the last flush are enough, also when only the
        // focus made them stale; computing them again for each call would
        // make a loop of `focus()` calls quadratic.
        if self.styles.is_some() {
            return self.rendered_in_full_styles(node);
        }
        // After a DOM change: the styles of the element and its ancestors
        // only, not of the whole document (a loop of "append an input,
        // `focus()`" would restyle the document at each step). The result
        // is that of a full restyle: an element is not rendered if it or
        // an ancestor has `display: none` (a full restyle gives such
        // descendants no style).
        let Some(style) = self.query_element_style(node) else {
            // Without styles (the style sheets have not loaded) nothing is
            // rendered yet; the element counts as rendered.
            return true;
        };
        // The query ran the style pass of the whole document when an element of the chain
        // has a transition (a style change event): the chain was not kept, the full styles
        // are there (M15 step 6a: the first `focus()` of the first item of the Settings
        // menu, in the animation frame after `showPopover()`, found no styles of the
        // ancestors and failed; Chromium's `focus()` updates style first).
        if self.styles.is_some() {
            return self.rendered_in_full_styles(node);
        }
        if style.display == Display::None || !super::queries::is_active(&style) {
            return false;
        }
        // The flat ancestors: the ancestors of a shadow element are in the
        // shadow tree and then those of its host.
        let dom = &self.dom;
        let styles = &self.element_styles;
        dom.flat_ancestors(node)
            .filter(|&n| dom.node(n).is_element())
            .all(|n| styles.get(&n).is_some_and(|s| s.display != Display::None))
    }

    /// [`DocumentState::script_is_rendered`] by the full style map: the element has a style
    /// (an element below `display: none` has none), it is visible, not inert and not in skipped
    /// contents.
    fn rendered_in_full_styles(&self, node: NodeId) -> bool {
        let Some(styles) = &self.styles else {
            return false;
        };
        styles
            .get(node)
            .is_some_and(|s| s.display != Display::None && super::queries::is_active(s))
            && !super::queries::in_skipped_contents(&self.dom, styles, node)
    }

    /// HTML "focus delegate" of a shadow host whose root delegates focus
    /// (measured in Chromium 148, case `focus-shadow`): the first element
    /// with the `autofocus` attribute that can be focused, else the first
    /// element that can be, in flat tree order. A host that delegates
    /// focus is not a focusable area itself and its tree is searched in
    /// its place (its own `tabindex` does not count). `None` if the host
    /// does not delegate focus or the tree has no such element.
    pub(crate) fn script_focus_delegate(&mut self, host: NodeId) -> Option<NodeId> {
        if !self.dom.delegates_focus(host) {
            return None;
        }
        for autofocus_only in [true, false] {
            let mut stack: Vec<NodeId> = self.dom.flat_children(host).collect();
            stack.reverse();
            while let Some(node) = stack.pop() {
                let Some(element) = self.dom.element(node) else {
                    continue;
                };
                let wanted = !autofocus_only || element.has_attr("autofocus");
                if wanted && !self.dom.delegates_focus(node) && self.script_can_focus(node) {
                    return Some(node);
                }
                let mark = stack.len();
                stack.extend(self.dom.flat_children(node));
                stack[mark..].reverse();
            }
        }
        None
    }

    /// Moves the focus. The styles that depend on `:focus` are outdated
    /// until the next flush.
    pub(crate) fn script_set_focus(&mut self, node: Option<NodeId>, visible: bool) {
        if let Some(old) = self.states.focus.filter(|&old| Some(old) != node) {
            self.keep_composed_text(old);
        }
        if let Some(old) = self.states.focus.filter(|&old| Some(old) != node)
            && self.forms.value_mut().note_blur(old)
        {
            self.controls_stale = true;
        }
        let mut states = self.states.clone();
        states.focus = node;
        states.focus_visible = visible && node.is_some();
        let changed = self.states.changes(&states);
        self.states = states;
        if changed.is_empty() {
            return;
        }
        self.clear_element_styles();
        let affected = self
            .stylist
            .as_ref()
            .is_none_or(|s| s.state_dependencies().intersects(changed));
        if affected {
            self.styles_stale = true;
            self.invalidate_layout();
        }
    }

    /// True if the user edited the text control `node` since its last
    /// `change` event and its value differs from the one before the edit.
    /// Forgets the edit of the control.
    pub(crate) fn script_take_pending_change(&mut self, node: NodeId) -> bool {
        self.keep_composed_text(node);
        if self
            .commit_baseline
            .as_ref()
            .is_none_or(|(n, _)| *n != node)
        {
            return false;
        }
        let Some((_, before)) = self.commit_baseline.take() else {
            return false;
        };
        self.script_control_value(node)
            .is_some_and(|value| value != before)
    }

    /// Notes that the user is about to edit the text control `node`: its
    /// value now is the one that `change` compares with, unless an earlier
    /// edit of the control noted it.
    pub(crate) fn note_user_edit(&mut self, node: NodeId) {
        if self
            .commit_baseline
            .as_ref()
            .is_some_and(|(n, _)| *n == node)
        {
            return;
        }
        let value = self.script_control_value(node).unwrap_or_default();
        self.commit_baseline = Some((node, value));
    }

    /// Puts the text that an input method composes in control `node` into its
    /// value: the control loses the focus or cannot be edited any more. Returns
    /// true if the value changed.
    pub(crate) fn keep_composed_text(&mut self, node: NodeId) -> bool {
        let state = self.forms.value().get(node);
        if state.is_none_or(|s| s.edit.shown_composition().is_none()) {
            return false;
        }
        self.note_user_edit(node);
        let Some(state) = self.forms.value_mut().get_mut(node) else {
            return false;
        };
        let changed = state.edit.keep_composed();
        state.dirty |= changed;
        state.user_edited |= changed;
        self.controls_stale = true;
        self.invalidate_layout();
        changed
    }

    /// Stores the request to follow the link of `node` (an `a` or `area`
    /// element). False if it has no link.
    pub(crate) fn script_request_hyperlink(&mut self, node: NodeId) -> bool {
        self.process_changes();
        let Some(url) = link_target(&self.dom, node, self.base_url.value()) else {
            return false;
        };
        let target = crate::hit_test::navigation_target(&self.dom, node);
        if let Some(name) = download_name(&self.dom, node) {
            self.note_download(LinkDownload {
                url,
                name,
                target,
                content: None,
                earlier: None,
            });
            return true;
        }
        self.script_requests.navigation = Some(ScriptNavigation::Link(url, target));
        true
    }

    /// See `swb_web::Host::blob_download`.
    pub(crate) fn script_blob_download(&self, node: NodeId) -> Option<String> {
        download_name(&self.dom, node)?;
        let url = link_target(&self.dom, node, self.base_url.value())?;
        (url.scheme() == "blob").then(|| url.into())
    }

    /// See `swb_web::Host::save_blob`.
    pub(crate) fn script_save_blob(&mut self, node: NodeId, content: (Vec<u8>, String)) {
        let Some(url) = link_target(&self.dom, node, self.base_url.value()) else {
            return;
        };
        self.note_download(LinkDownload {
            url,
            name: download_name(&self.dom, node).unwrap_or_default(),
            target: crate::hit_test::navigation_target(&self.dom, node),
            content: Some(content),
            earlier: None,
        });
    }

    fn note_download(&mut self, mut download: LinkDownload) {
        if self.script_requests.downloads.len() < MAX_DOWNLOADS {
            download.earlier = self.script_requests.navigation.take();
            self.script_requests.downloads.push(download);
        } else {
            log::warn!(
                "too many downloads in one task: not saving {}",
                download.url
            );
        }
    }

    /// The invalid controls of `form`.
    pub(crate) fn script_invalid_controls(&mut self, form: NodeId) -> Vec<NodeId> {
        self.ensure_forms();
        let own = self.forms_outside(form);
        let forms = own.as_ref().unwrap_or(self.forms.value());
        forms.invalid_controls(&self.dom, form, &self.validity)
    }

    /// The states of the controls in the tree of `node` if that is not the window's document:
    /// pages also fill and check forms that they never put into it.
    fn forms_outside(&self, node: NodeId) -> Option<Forms> {
        let root = self.dom.shadow_including_root(node);
        (root != NodeId::DOCUMENT)
            .then(|| Forms::of_tree(&self.dom, root, &self.seeds, self.forms.value()))
    }

    /// Stores the request to submit `form`. False if the submission does
    /// not navigate.
    pub(crate) fn script_request_form_submission(
        &mut self,
        form: NodeId,
        submitter: Option<NodeId>,
        coordinate: (i32, i32),
        entries: Option<Vec<FormDataEntry>>,
    ) -> bool {
        self.process_changes();
        self.ensure_forms();
        let cx = FormContext {
            doc: &self.dom,
            forms: self.forms.value(),
            base_url: self.base_url.value(),
            document_url: &self.url,
            encoding: self.encoding,
        };
        let submitter = match submitter {
            Some(node) => Submitter::Button {
                node,
                coordinate: Some(coordinate),
            },
            None => Submitter::Form,
        };
        let entries = entries.map(|list| list.into_iter().map(entry_of).collect());
        let Some(request) = form_submission_with(&cx, form, submitter, entries) else {
            return false;
        };
        if !self.may_load(&request.url) {
            log::warn!("not allowed to submit a form to {}", request.url);
            return false;
        }
        self.script_requests.navigation = Some(ScriptNavigation::Form(request));
        true
    }

    /// The entry list of `form` as a submission by `submitter` builds it.
    pub(crate) fn script_form_entries(
        &mut self,
        form: NodeId,
        submitter: Option<NodeId>,
        coordinate: (i32, i32),
    ) -> Vec<FormDataEntry> {
        self.process_changes();
        self.ensure_forms();
        let own = self.forms_outside(form);
        let cx = FormContext {
            doc: &self.dom,
            forms: own.as_ref().unwrap_or(self.forms.value()),
            base_url: self.base_url.value(),
            document_url: &self.url,
            encoding: self.encoding,
        };
        let submitter = match submitter {
            Some(node) => Submitter::Button {
                node,
                coordinate: Some(coordinate),
            },
            None => Submitter::Form,
        };
        form_entries(&cx, form, submitter)
            .into_iter()
            .map(|entry| FormDataEntry {
                name: entry.name,
                value: match entry.value {
                    EntryValue::Text(text) => FormDataValue::Text(text),
                    EntryValue::File(file) => FormDataValue::File(file),
                },
            })
            .collect()
    }

    /// The reset algorithm of `form`. The values that scripts wrote to
    /// controls outside the document are forgotten.
    pub(crate) fn script_reset_form(&mut self, form: NodeId) {
        for node in self.dom.descendants(form).collect::<Vec<_>>() {
            self.seeds.forget(node);
        }
        self.ensure_forms();
        for node in self.forms.value_mut().reset(&self.dom, form) {
            self.seeds.forget(node);
        }
        self.controls_stale = true;
        self.invalidate_layout();
    }

    /// The checked radio button in the group of `radio`.
    pub(crate) fn script_checked_radio(&mut self, radio: NodeId) -> Option<NodeId> {
        self.ensure_forms();
        if !crate::forms::select_is_attached(&self.dom, radio) {
            let owner = crate::forms::current_owner(&self.dom, radio);
            return crate::forms::group(&self.dom, radio, owner, &mut 0)
                .into_iter()
                .find(|&n| crate::forms::is_checked(&self.dom, &self.seeds, n));
        }
        let forms = self.forms.value();
        forms
            .radio_group(&self.dom, radio)
            .into_iter()
            .find(|&n| forms.checked(n).unwrap_or(false))
    }
}
