//! Form controls: their state (value, checkedness, selected options), the
//! parts of the HTML forms model that the page needs (form owners, radio
//! button groups, labels, reset, validity), and what style needs from
//! them. What layout needs is in `view.rs`, submission in `submit.rs`, the
//! encodings of form data in `encode.rs`.
//!
//! The state is not in the DOM: the `value`, `checked` and `selected`
//! attributes are only the defaults. [`Forms`] holds the state of every
//! control of a document, keyed by element, with the form owners and the
//! other facts that derive from attributes. The document rebuilds it when
//! the DOM changed ([`Forms::rebuild`], keyed by the DOM generation); a
//! control that the user changed keeps its state (its dirty flag), the
//! others take the defaults of their new attributes.
//!
//! <https://html.spec.whatwg.org/multipage/forms.html>. Deliberate
//! simplifications: date, time, color and range inputs are text fields
//! (not on macOS: `bars.rs`, `dates.rs`); file inputs are buttons without a
//! file; list boxes (`<select multiple>`
//! or `size` > 1) look like drop-downs; image buttons show their `alt`
//! text instead of the image.

pub(crate) mod bars;
mod custom;
pub(crate) mod dates;
mod detached;
pub(crate) mod encode;
pub(crate) mod files;
pub(crate) mod numbers;
mod script;
mod select;
mod submit;
mod validity;
mod values;
mod view;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use swb_css::ElementState;
use swb_dom::{Document, ElementData, NodeId, local_name, parse_non_negative_u32};
use swb_layout::Point;
use swb_style::{DisabledElements, FIELD_PARTS};

use crate::edit::TextEdit;
use swb_web::ChosenFiles;

pub(crate) use custom::{custom_is_invalid, custom_validity};
pub(crate) use detached::{detached_state, group, is_checked, is_newest};
pub(crate) use script::{
    Seeds, option_is_disabled, options_of_detached, select_is_attached, select_of_option,
};
pub(crate) use select::{option_label, option_value, settle};
pub(crate) use submit::{
    FormContext, FormRequest, Submitter, blocking_fields, default_button, entry_of, form_entries,
    form_submission, form_submission_with,
};
pub(crate) use validity::{MAX_CUSTOM_BYTES, Subject, Validity, ValidityCx, message, validity};
pub(crate) use view::{LayoutControls, color, display_offset, value_offset};

use select::select_options;
use values::sanitize;

/// The `type` of an `input` element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputType {
    Text,
    Search,
    Tel,
    Url,
    Email,
    Password,
    Number,
    Hidden,
    Checkbox,
    Radio,
    Submit,
    Reset,
    Button,
    Image,
    File,
    /// Shown as a text field.
    Range,
    /// Shown as a text field.
    Color,
    /// A date or time type, shown as a text field.
    Date(DateType),
}

/// The date and time types of `input`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DateType {
    Date,
    Month,
    Week,
    Time,
    DateTimeLocal,
}

impl InputType {
    /// The type of an `input` element. A missing or unknown `type` is
    /// `text`. The value is not trimmed (`type=" checkbox"` is a text
    /// field), as in the specification and Chromium.
    pub(crate) fn of(e: &ElementData) -> InputType {
        let Some(t) = e.attr("type") else {
            return InputType::Text;
        };
        match t.to_ascii_lowercase().as_str() {
            "search" => InputType::Search,
            "tel" => InputType::Tel,
            "url" => InputType::Url,
            "email" => InputType::Email,
            "password" => InputType::Password,
            "number" => InputType::Number,
            "hidden" => InputType::Hidden,
            "checkbox" => InputType::Checkbox,
            "radio" => InputType::Radio,
            "submit" => InputType::Submit,
            "reset" => InputType::Reset,
            "button" => InputType::Button,
            "image" => InputType::Image,
            "file" => InputType::File,
            "range" => InputType::Range,
            "color" => InputType::Color,
            "date" => InputType::Date(DateType::Date),
            "month" => InputType::Date(DateType::Month),
            "week" => InputType::Date(DateType::Week),
            "time" => InputType::Date(DateType::Time),
            "datetime-local" => InputType::Date(DateType::DateTimeLocal),
            _ => InputType::Text,
        }
    }

    /// True for the types that swb shows as a text field.
    pub(crate) fn is_text(self) -> bool {
        matches!(
            self,
            InputType::Text
                | InputType::Search
                | InputType::Tel
                | InputType::Url
                | InputType::Email
                | InputType::Password
                | InputType::Number
                | InputType::Range
                | InputType::Color
                | InputType::Date(_)
        )
    }

    /// True for the types whose fields block implicit submission when a
    /// form has more than one of them.
    /// <https://html.spec.whatwg.org/multipage/form-control-infrastructure.html#field-that-blocks-implicit-submission>
    pub(crate) fn blocks_implicit_submission(self) -> bool {
        self.is_text() && !matches!(self, InputType::Range | InputType::Color)
    }

    /// True for the types to which `maxlength` applies (and `size`, which
    /// sets the width).
    /// <https://html.spec.whatwg.org/multipage/input.html#do-not-apply>
    pub(crate) fn has_size(self) -> bool {
        matches!(
            self,
            InputType::Text
                | InputType::Search
                | InputType::Url
                | InputType::Tel
                | InputType::Email
                | InputType::Password
        )
    }
}

/// The `type` of a `<button>` element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ButtonType {
    Submit,
    Reset,
    Button,
}

/// What kind of form control an element is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ControlType {
    Input(InputType),
    TextArea,
    Select,
    Button(ButtonType),
}

impl ControlType {
    /// The control type of an element, if it is a form control.
    pub(crate) fn of(e: &ElementData) -> Option<ControlType> {
        if !e.is_html() {
            return None;
        }
        Some(match &**e.local_name() {
            "input" => ControlType::Input(InputType::of(e)),
            "textarea" => ControlType::TextArea,
            "select" => ControlType::Select,
            "button" => ControlType::Button(match e.button_type_keyword() {
                Some("reset") => ButtonType::Reset,
                Some("button") => ButtonType::Button,
                // A button with a command is no submit button unless its
                // `type` says so (HTML `command`, measured in Chromium 148).
                None if e.is_command_button() => ButtonType::Button,
                _ => ButtonType::Submit,
            }),
            _ => return None,
        })
    }

    /// True for text fields and text areas.
    pub(crate) fn is_text(self) -> bool {
        match self {
            ControlType::Input(t) => t.is_text(),
            ControlType::TextArea => true,
            _ => false,
        }
    }

    /// True for the fields that the user edits as text, with a caret. On macOS a slider,
    /// a color and a date or time have parts of their own instead.
    pub(crate) fn has_caret(self) -> bool {
        let parts = match self {
            ControlType::Input(InputType::Range) => bars::ON,
            ControlType::Input(InputType::Color | InputType::Date(_)) => FIELD_PARTS,
            _ => false,
        };
        self.is_text() && !parts
    }

    /// True for the controls that layout does not draw as one: hidden ones, and image
    /// buttons, which are images (ADR 0224).
    pub(crate) fn has_no_control_box(self) -> bool {
        matches!(
            self,
            ControlType::Input(InputType::Hidden | InputType::Image)
        )
    }

    /// True for submit buttons: `input` of type submit or image, and
    /// `<button>` of type submit.
    pub(crate) fn is_submit_button(self) -> bool {
        matches!(
            self,
            ControlType::Input(InputType::Submit | InputType::Image)
                | ControlType::Button(ButtonType::Submit)
        )
    }

    /// True for buttons of any kind.
    pub(crate) fn is_button(self) -> bool {
        matches!(
            self,
            ControlType::Input(
                InputType::Submit | InputType::Reset | InputType::Button | InputType::Image
            ) | ControlType::Button(_)
        )
    }

    /// True for checkboxes and radio buttons.
    pub(crate) fn is_checkable(self) -> bool {
        matches!(
            self,
            ControlType::Input(InputType::Checkbox | InputType::Radio)
        )
    }

    /// True for the controls to which `readonly` applies.
    /// <https://html.spec.whatwg.org/multipage/input.html#do-not-apply>
    fn has_readonly(self) -> bool {
        match self {
            ControlType::Input(t) => {
                t.has_size() || matches!(t, InputType::Number | InputType::Date(_))
            }
            other => other == ControlType::TextArea,
        }
    }

    /// True for the controls to which `required` applies.
    fn has_required(self) -> bool {
        match self {
            ControlType::Input(t) => {
                self.has_readonly()
                    || matches!(t, InputType::Checkbox | InputType::Radio | InputType::File)
            }
            other => matches!(other, ControlType::Select | ControlType::TextArea),
        }
    }
}

/// The selectedness of one option of a select.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OptionState {
    pub(crate) node: NodeId,
    pub(crate) selected: bool,
    /// The dirtiness flag of the option: a script or the user set its
    /// selectedness. A change of its `selected` attribute then leaves the
    /// selectedness alone; a reset clears the flag.
    /// <https://html.spec.whatwg.org/multipage/form-elements.html#concept-option-dirtiness>
    pub(crate) dirty: bool,
}

/// The state of one form control.
#[derive(Clone, Debug)]
pub(crate) struct ControlState {
    pub(crate) ty: ControlType,
    /// The value of text fields and text areas, with the caret and the
    /// selection. Other controls do not use it.
    pub(crate) edit: TextEdit,
    pub(crate) checked: bool,
    /// When the control last became checked, by the clock of
    /// [`Forms::next_stamp`] (0: from the `checked` attribute). Of the
    /// checked radio buttons of a group, the newest stays checked.
    pub(crate) checked_at: u64,
    /// The scroll offset of the text, from the last layout.
    pub(crate) scroll: Point,
    /// For a select: its options in tree order.
    pub(crate) options: Vec<OptionState>,
    /// For a select: true if it had the `multiple` attribute when the
    /// state was built.
    pub(crate) multiple: bool,
    /// For a select: the display size when the state was built.
    pub(crate) display_size: u32,
    /// The form owner.
    pub(crate) owner: Option<NodeId>,
    /// True if the control is disabled.
    pub(crate) disabled: bool,
    /// True if the control is barred from constraint validation
    /// (disabled, read-only, hidden, in a `datalist`, or a button that
    /// does not submit).
    barred: bool,
    /// True if the user changed the value last (not a script, not a
    /// reset): `tooLong` and `tooShort` exist only then.
    /// <https://html.spec.whatwg.org/multipage/form-control-infrastructure.html#attr-fe-maxlength>
    pub(crate) user_edited: bool,
    /// The user interacted with the control, for `:user-valid` and
    /// `:user-invalid`: it lost the focus after a user edit, or a
    /// submission of its form failed validation (measured in Chromium).
    /// A reset clears it.
    /// <https://html.spec.whatwg.org/multipage/semantics-other.html#selector-user-valid>
    pub(crate) interacted: bool,
    /// True after the user changed the control: the dirty value flag of
    /// text fields and text areas, the dirty checkedness flag of
    /// checkboxes and radio buttons, and for a select, that the user
    /// selected an option. A dirty control keeps its state when the DOM
    /// changes; a reset clears the flag.
    /// <https://html.spec.whatwg.org/multipage/input.html#concept-input-value-dirty-flag>
    pub(crate) dirty: bool,
    /// For a file input: the files that the user or a script chose.
    pub(crate) files: ChosenFiles,
    /// For a date or time field on macOS: the parts that the user is filling
    /// ([`dates::DateEntry::of`] gives the ones that count).
    pub(crate) date: Option<Box<dates::DateEntry>>,
}

impl ControlState {
    /// True for a text field or a text area that can be edited: not
    /// disabled and without a `readonly` attribute. `e` is the control's
    /// element.
    pub(crate) fn is_editable(&self, e: &ElementData) -> bool {
        self.ty.is_text() && !self.disabled && !e.has_attr("readonly")
    }

    /// True for a control that can be edited as text ([`ControlType::has_caret`]).
    pub(crate) fn takes_typing(&self, e: &ElementData) -> bool {
        self.ty.has_caret() && self.is_editable(e)
    }

    /// A script wrote the value `value`: that ends an entry of the user, except one
    /// that has this value.
    pub(crate) fn date_written(&mut self, value: &str) {
        if let Some(date) = &mut self.date
            && (date.value() != value || date.is_incomplete())
        {
            date.clear(true);
        }
    }
}

/// The states of all form controls of a document.
#[derive(Debug, Default)]
pub(crate) struct Forms {
    controls: HashMap<NodeId, ControlState>,
    /// The `form` and `fieldset` elements, which match `:valid` and
    /// `:invalid` as their controls do.
    containers: Vec<NodeId>,
    /// The select of each option.
    option_select: HashMap<NodeId, NodeId>,
    /// The last stamp of [`Forms::next_stamp`].
    stamp: u64,
    /// True from a change that the user made to the caret or the selection
    /// of a text field (typing, a key, a click, the focus) until the next
    /// layout: that layout scrolls the text so that the caret is visible.
    /// A script that sets the `value` does not scroll the text of a field
    /// (Chromium; probe case `input-scroll-typed-then-set`).
    pub(crate) reveal_focus: bool,
    /// The files of file inputs, also of those outside the document.
    pub(super) files: Rc<files::Files>,
    /// The form-associated custom elements (`custom.rs`).
    custom: custom::CustomControls,
}

impl Forms {
    /// Forgets the controls that left the arena `dom`. The states of the others stay valid.
    pub(crate) fn drop_gone(&mut self, dom: &Document) {
        self.controls.retain(|node, _| dom.has(*node));
        self.containers.retain(|node| dom.has(*node));
        self.option_select
            .retain(|option, select| dom.has(*option) && dom.has(*select));
        if self.files.has_gone(dom) {
            Rc::make_mut(&mut self.files).drop_gone(dom);
        }
        self.custom.drop_gone(dom);
    }
}

impl Forms {
    /// The controls of `doc` with their default state.
    #[cfg(test)]
    pub(crate) fn new(doc: &Document) -> Forms {
        Forms::rebuild(&Forms::default(), doc, &Seeds::default())
    }

    /// The next value of the clock that orders the checkedness changes.
    pub(crate) fn next_stamp(&mut self) -> u64 {
        self.stamp += 1;
        self.stamp
    }

    /// The controls of `doc` with their default state, without the groups of the radio
    /// buttons, and the radio buttons with a `checked` attribute in tree order. `stamp`: the
    /// clock of the states before it.
    fn new_with(doc: &Document, stamp: u64) -> (Forms, Vec<NodeId>) {
        let ids = doc.element_ids();
        let disabled_elements = DisabledElements::new(doc);
        let mut forms = Forms {
            stamp,
            ..Forms::default()
        };
        let mut radios = Vec::new();
        for node in doc.shadow_including_descendants(NodeId::DOCUMENT) {
            let Some(e) = doc.element(node) else {
                continue;
            };
            let Some(ty) = ControlType::of(e) else {
                if e.is_form_associated() {
                    forms.add_custom(doc, node);
                }
                if e.is_html() && matches!(&**e.local_name(), "form" | "fieldset") {
                    forms.containers.push(node);
                }
                continue;
            };
            let disabled = disabled_elements.contains(node);
            let barred = is_barred(doc, node, e, ty, disabled);
            let state = ControlState {
                owner: form_owner(doc, node, |id| ids.get(id).copied()),
                disabled,
                barred,
                ..default_state(doc, node, ty, &disabled_elements)
            };
            if ty == ControlType::Input(InputType::Radio) && state.checked {
                radios.push(node);
            }
            for option in &state.options {
                forms.option_select.insert(option.node, node);
            }
            forms.controls.insert(node, state);
        }
        (forms, radios)
    }

    /// The controls of `doc` after a change of the DOM, from the states
    /// before it (`old`). The form owners, the disabled states, the options
    /// of selects and the defaults are computed again. A control that the
    /// user changed (its dirty flag) keeps its value, checkedness or
    /// selected options; another one keeps its caret and selection if its
    /// value stays the same. Of the checked radio buttons of a group, the
    /// newest one stays checked: the last one that was inserted, moved or
    /// got the attribute ([`Seeds::set_newest`]).
    pub(crate) fn rebuild(old: &Forms, doc: &Document, seeds: &Seeds) -> Forms {
        let (mut forms, by_attribute) = Forms::new_with(doc, old.stamp);
        forms.reveal_focus = old.reveal_focus;
        forms.take_files(&old.files);
        forms.take_custom_values(old);
        let mut radios_restored = false;
        let mut newest = Vec::new();
        for (node, state) in &mut forms.controls {
            let is_radio = state.ty == ControlType::Input(InputType::Radio);
            let Some(previous) = old.controls.get(node) else {
                if is_radio && state.checked {
                    newest.push(*node);
                }
                continue;
            };
            if previous.ty != state.ty {
                radios_restored |= carry_type_change(doc, *node, state, previous);
                // A button that became a radio button is inserted into its
                // group: the newest one.
                if is_radio && state.checked {
                    newest.push(*node);
                }
                continue;
            }
            state.checked_at = previous.checked_at;
            state.scroll = previous.scroll;
            state.interacted = previous.interacted;
            state.date.clone_from(&previous.date);
            if state.ty == ControlType::Select {
                merge_options(doc, *node, state, previous, seeds);
            }
            if previous.dirty {
                state.dirty = true;
                if state.ty.is_text() {
                    state.edit = previous.edit.clone();
                    state.user_edited = previous.user_edited;
                }
                if state.ty.is_checkable() {
                    radios_restored |= is_radio && previous.checked != state.checked;
                    state.checked = previous.checked;
                }
            } else if state.ty.is_text() && previous.edit.text() == state.edit.text() {
                state.edit = previous.edit.clone();
            } else if state.ty.is_text() {
                // A new default value (the `value` attribute or the content
                // of a text area changed): the selection stays, cut to the
                // new text (measured).
                let (start, end) = previous.edit.selection_utf16();
                state
                    .edit
                    .select_range_utf16(start, end, previous.edit.is_backward());
            }
            // A checked radio button that moved to another form owner is
            // inserted into its new group: the newest (measured).
            let moved = previous.owner != state.owner;
            if is_radio && state.checked && (moved || seeds.newest(*node).is_some()) {
                radios_restored |= moved;
                newest.push(*node);
            }
        }
        forms.stamp_newest(newest, &by_attribute, seeds);
        let checked: Vec<NodeId> = if radios_restored {
            doc.shadow_including_descendants(NodeId::DOCUMENT)
                .filter(|&n| {
                    forms
                        .get(n)
                        .is_some_and(|s| s.ty == ControlType::Input(InputType::Radio) && s.checked)
                })
                .collect()
        } else {
            by_attribute
        };
        forms.keep_last_checked(doc, &checked);
        forms
    }

    /// Gives the radio buttons `newest` their place among the checked ones: after all others,
    /// first those without an entry in `seeds`, in tree order (`by_attribute`), then the
    /// others in the order of their entries.
    fn stamp_newest(&mut self, mut newest: Vec<NodeId>, by_attribute: &[NodeId], seeds: &Seeds) {
        if newest.len() > 1 {
            let rank: HashMap<NodeId, usize> = by_attribute.iter().copied().zip(1..).collect();
            newest.sort_unstable_by_key(|node| {
                let time = seeds.newest(*node).unwrap_or(0);
                (time, rank.get(node).copied().unwrap_or(0), *node)
            });
        }
        for node in newest {
            let stamp = self.next_stamp();
            if let Some(state) = self.get_mut(node) {
                state.checked_at = stamp;
            }
        }
    }

    /// The number of controls with a state.
    pub(crate) fn count(&self) -> usize {
        self.controls.len()
    }

    /// Unchecks every radio button in `checked` (checked radio buttons in
    /// tree order) except the last one of each group: setting a radio
    /// button's checkedness unchecks the others of its group. Those are
    /// dirty from then on: their attribute does not count any more
    /// (measured).
    fn keep_last_checked(&mut self, doc: &Document, checked: &[NodeId]) {
        let mut last: HashMap<RadioKey<'_>, NodeId> = HashMap::new();
        for &node in checked {
            if let Some(key) = self.radio_key(doc, node) {
                let at = |n: NodeId| self.get(n).map_or(0, |s| s.checked_at);
                // The newest checkedness wins; among equal ones, the last
                // in tree order.
                if last.get(&key).is_none_or(|&prev| at(prev) <= at(node)) {
                    last.insert(key, node);
                }
            }
        }
        let unchecked: Vec<NodeId> = checked
            .iter()
            .copied()
            .filter(|&n| {
                self.radio_key(doc, n)
                    .is_some_and(|key| last.get(&key) != Some(&n))
            })
            .collect();
        for node in unchecked {
            if let Some(state) = self.get_mut(node) {
                state.checked = false;
                state.dirty = true;
            }
        }
    }

    /// The state of control `node`.
    pub(crate) fn get(&self, node: NodeId) -> Option<&ControlState> {
        self.controls.get(&node)
    }

    /// The state of control `node`, for changing it.
    pub(crate) fn get_mut(&mut self, node: NodeId) -> Option<&mut ControlState> {
        self.controls.get_mut(&node)
    }

    /// The type of control `node`.
    pub(crate) fn control_type(&self, node: NodeId) -> Option<ControlType> {
        self.get(node).map(|s| s.ty)
    }

    /// Gives the slider, number or color field `node` the value nearest to `value`, as a
    /// change of the user. True if it changed.
    pub(crate) fn set_by_user(&mut self, doc: &Document, node: NodeId, value: &str) -> bool {
        let Some(element) = doc.element(node) else {
            return false;
        };
        let Some(state) = self.get_mut(node) else {
            return false;
        };
        let old = sanitize_value(element, state.ty, state.edit.text());
        let value = sanitize_value(element, state.ty, value);
        if value == old {
            return false;
        }
        state.edit.replace_text(&value);
        state.dirty = true;
        state.interacted = true;
        true
    }

    /// Gives the date or time field `node` the entry `entry`, which the user `edited` or
    /// only moved in. True if its value changed.
    pub(crate) fn set_date(&mut self, node: NodeId, entry: dates::DateEntry, edited: bool) -> bool {
        let Some(state) = self.get_mut(node) else {
            return false;
        };
        let value = entry.value().to_owned();
        state.date = Some(Box::new(entry));
        state.user_edited |= edited;
        let changed = value != state.edit.text();
        if changed {
            state.edit.replace_text(&value);
            state.dirty = true;
        }
        changed
    }

    /// True if `node` is a text field or a text area.
    pub(crate) fn is_text_control(&self, node: NodeId) -> bool {
        self.control_type(node).is_some_and(ControlType::is_text)
    }

    /// The form owner of control `node`.
    pub(crate) fn owner(&self, node: NodeId) -> Option<NodeId> {
        self.get(node)?.owner
    }

    /// True if control `node` is disabled.
    pub(crate) fn is_disabled(&self, node: NodeId) -> bool {
        self.get(node).is_some_and(|s| s.disabled)
    }

    /// The value of a control as the `value` IDL attribute returns it
    /// (<https://html.spec.whatwg.org/multipage/input.html#dom-input-value>),
    /// the value of the first selected option of a select, or the value of
    /// an option.
    pub(crate) fn value(&self, doc: &Document, node: NodeId) -> Option<String> {
        if self.option_select.contains_key(&node) {
            return Some(option_value(doc, node));
        }
        let state = self.get(node)?;
        Some(state_value(doc.element(node)?, doc, state))
    }

    /// The checkedness of a checkbox or radio button, or the selectedness
    /// of an option.
    pub(crate) fn checked(&self, node: NodeId) -> Option<bool> {
        if let Some(select) = self.option_select.get(&node) {
            return self
                .get(*select)?
                .options
                .iter()
                .find(|o| o.node == node)
                .map(|o| o.selected);
        }
        let state = self.get(node)?;
        state.ty.is_checkable().then_some(state.checked)
    }

    /// Sets the checkedness of a checkbox or radio button (as the user
    /// does). Checking a radio button unchecks the others of its group.
    /// Returns true if anything changed.
    pub(crate) fn set_checked(&mut self, doc: &Document, node: NodeId, checked: bool) -> bool {
        let Some(state) = self.get_mut(node) else {
            return false;
        };
        let changed = state.checked != checked;
        state.checked = checked;
        state.dirty = true;
        let is_radio = state.ty == ControlType::Input(InputType::Radio);
        if checked {
            let stamp = self.next_stamp();
            if let Some(state) = self.get_mut(node) {
                state.checked_at = stamp;
            }
        }
        if !(checked && is_radio) {
            return changed;
        }
        let mut changed = changed;
        for other in self.radio_group(doc, node) {
            if other != node
                && let Some(state) = self.get_mut(other)
            {
                changed |= state.checked;
                state.dirty |= state.checked;
                state.checked = false;
            }
        }
        changed
    }

    /// Selects option `index` of a drop-down select (as the user does).
    /// Returns true if the selection changed.
    pub(crate) fn select_option(&mut self, select: NodeId, index: usize) -> bool {
        let Some(state) = self.get_mut(select) else {
            return false;
        };
        if state.options.get(index).is_none_or(|o| o.selected) {
            return false;
        }
        for (i, option) in state.options.iter_mut().enumerate() {
            option.selected = i == index;
            option.dirty |= i == index;
        }
        state.dirty = true;
        true
    }

    /// The user turned the option `index` of the select `select` with `multiple`
    /// on or off. True if there is such an option.
    pub(crate) fn toggle_option(&mut self, select: NodeId, index: usize) -> bool {
        let Some(state) = self.get_mut(select) else {
            return false;
        };
        let Some(option) = state.options.get_mut(index) else {
            return false;
        };
        option.selected = !option.selected;
        option.dirty = true;
        state.dirty = true;
        true
    }

    /// Resets the controls whose form owner is `form` to their defaults.
    /// Returns them, so that the caller can forget what scripts wrote to
    /// them.
    /// <https://html.spec.whatwg.org/multipage/form-control-infrastructure.html#concept-form-reset>
    pub(crate) fn reset(&mut self, doc: &Document, form: NodeId) -> Vec<NodeId> {
        let nodes: Vec<NodeId> = doc
            .shadow_including_descendants(NodeId::DOCUMENT)
            .filter(|&n| self.owner(n) == Some(form))
            .collect();
        let disabled_elements = DisabledElements::new(doc);
        let mut checked_radios = Vec::new();
        for &node in &nodes {
            let Some(old) = self.get(node) else {
                continue;
            };
            let mut state = ControlState {
                scroll: old.scroll,
                owner: old.owner,
                disabled: old.disabled,
                barred: old.barred,
                ..default_state(doc, node, old.ty, &disabled_elements)
            };
            // A reset to the same value keeps the selection (measured).
            // After a reset to another value, Chromium (measured) types at
            // the end of a text field and at the start of a text area.
            if state.ty.is_text() && old.edit.text() == state.edit.text() {
                state.edit = old.edit.clone();
            } else if state.ty.is_text() && state.ty != ControlType::TextArea {
                state.edit.text_end(false);
            }
            if state.ty == ControlType::Input(InputType::Radio) && state.checked {
                checked_radios.push(node);
            }
            self.controls.insert(node, state);
            self.drop_files(node);
        }
        self.keep_last_checked(doc, &checked_radios);
        nodes
    }

    /// The user left control `node`: if the user had edited it, it counts as
    /// interacted with (`:user-valid`, `:user-invalid`). True if that
    /// changed the state.
    pub(crate) fn note_blur(&mut self, node: NodeId) -> bool {
        match self.get_mut(node) {
            Some(state) if state.user_edited && !state.interacted => {
                state.interacted = true;
                true
            }
            _ => false,
        }
    }

    /// A submission of `form` failed validation: its controls count as
    /// interacted with. True if that changed a state.
    pub(crate) fn note_failed_submission(&mut self, form: NodeId) -> bool {
        let mut changed = false;
        for state in self.controls.values_mut() {
            if state.owner == Some(form) && !state.interacted {
                state.interacted = true;
                changed = true;
            }
        }
        changed
    }

    /// The states that style needs: [`swb_style::CONTROL_STATES`] of every
    /// control and option. Controls that are barred from constraint
    /// validation match neither `:valid` nor `:invalid`; a `form` or
    /// `fieldset` matches `:invalid` if a control of it does, else
    /// `:valid`. The pass is linear in the size of the document, plus a
    /// sort of the controls.
    pub(crate) fn element_states(
        &self,
        doc: &Document,
        indeterminate: &HashSet<NodeId>,
        cx: &ValidityCx,
    ) -> HashMap<NodeId, ElementState> {
        let mut out = HashMap::with_capacity(self.controls.len() + self.containers.len());
        let groups = self.radio_groups(doc);
        let mut invalid = Vec::new();
        cx.begin_pass();
        // In the order of the node ids, not of the map: when the `pattern`
        // matches use up the steps of the pass, the same controls get them
        // in every run.
        let mut nodes: Vec<NodeId> = self.controls.keys().copied().collect();
        nodes.sort_unstable();
        for node in nodes {
            let Some(state) = self.controls.get(&node) else {
                continue;
            };
            let Some(e) = doc.element(node) else {
                continue;
            };
            let mut flags = ElementState::empty();
            // Chromium (measured): an indeterminate checkbox is not `:checked`.
            let indeterminate_checkbox = state.ty == ControlType::Input(InputType::Checkbox)
                && indeterminate.contains(&node);
            if state.checked && state.ty.is_checkable() && !indeterminate_checkbox {
                flags |= ElementState::CHECKED;
            }
            // `:indeterminate`: a checkbox whose `indeterminate` property
            // a script set, and a radio button whose group has no checked
            // button.
            // <https://html.spec.whatwg.org/multipage/semantics-other.html#selector-indeterminate>
            let indeterminate = match state.ty {
                ControlType::Input(InputType::Checkbox) => indeterminate.contains(&node),
                ControlType::Input(InputType::Radio) => match self.radio_key(doc, node) {
                    Some(key) => !groups.checked.contains(&key),
                    None => !state.checked,
                },
                _ => false,
            };
            if indeterminate {
                flags |= ElementState::INDETERMINATE;
            }
            for option in &state.options {
                let selected = if option.selected {
                    ElementState::CHECKED
                } else {
                    ElementState::empty()
                };
                out.insert(option.node, selected);
            }
            if state.ty.is_text()
                && state.edit.text().is_empty()
                && e.attr("placeholder").is_some_and(|p| !p.is_empty())
            {
                flags |= ElementState::PLACEHOLDER_SHOWN;
            }
            if !state.barred {
                if self.is_invalid(doc, node, state, cx, Some(&groups)) {
                    flags |= ElementState::INVALID;
                    if state.interacted {
                        flags |= ElementState::USER_INVALID;
                    }
                    invalid.push(node);
                } else {
                    flags |= ElementState::VALID;
                    if state.interacted {
                        flags |= ElementState::USER_VALID;
                    }
                }
            }
            out.insert(node, flags);
        }
        let custom = self.custom.owners.keys();
        invalid.extend(custom.filter(|&&n| custom_is_invalid(doc, n)));
        self.container_states(doc, &invalid, &mut out);
        out
    }

    /// The states `:valid` and `:invalid` of the `form` and `fieldset`
    /// elements, given the candidate controls that are invalid.
    fn container_states(
        &self,
        doc: &Document,
        invalid: &[NodeId],
        out: &mut HashMap<NodeId, ElementState>,
    ) {
        let mut marked: HashSet<NodeId> = HashSet::new();
        // The ancestors that an earlier control walked: everything above
        // them is marked, so each node is visited once.
        let mut visited: HashSet<NodeId> = HashSet::new();
        for &node in invalid {
            let owner = self.owner(node);
            if let Some(form) = owner.or_else(|| *self.custom.owners.get(&node)?) {
                marked.insert(form);
            }
            for ancestor in doc.ancestors(node) {
                if !visited.insert(ancestor) {
                    break;
                }
                if doc.is_html_element(ancestor, &local_name!("fieldset")) {
                    marked.insert(ancestor);
                }
            }
        }
        for &container in &self.containers {
            let flag = if marked.contains(&container) {
                ElementState::INVALID
            } else {
                ElementState::VALID
            };
            out.insert(container, flag);
        }
    }

    /// True if the candidate control `node` fails constraint validation.
    fn is_invalid(
        &self,
        doc: &Document,
        node: NodeId,
        state: &ControlState,
        cx: &ValidityCx,
        groups: Option<&RadioGroups<'_>>,
    ) -> bool {
        let Some(element) = doc.element(node) else {
            return false;
        };
        let radio_missing = self.radio_missing(doc, node, state, groups);
        let subject = Subject {
            doc,
            element,
            node,
            state,
            radio_missing,
        };
        !validity(&subject, cx).is_valid()
    }

    /// The validity states and the candidate flag of control `node`, if it
    /// has a state; the radio button groups are looked up for this control
    /// alone.
    pub(crate) fn validity_of(
        &self,
        doc: &Document,
        node: NodeId,
        cx: &ValidityCx,
    ) -> Option<(Validity, bool)> {
        let state = self.get(node)?;
        let element = doc.element(node)?;
        let radio_missing = self.radio_missing(doc, node, state, None);
        let subject = Subject {
            doc,
            element,
            node,
            state,
            radio_missing,
        };
        Some((validity(&subject, cx), !state.barred))
    }

    /// The `validationMessage` of control `node`.
    pub(crate) fn validation_message(
        &self,
        doc: &Document,
        node: NodeId,
        cx: &ValidityCx,
    ) -> Option<String> {
        let state = self.get(node)?;
        let element = doc.element(node)?;
        let radio_missing = self.radio_missing(doc, node, state, None);
        let subject = Subject {
            doc,
            element,
            node,
            state,
            radio_missing,
        };
        Some(message(&subject, cx))
    }

    /// The controls whose form owner is `form` and that fail constraint
    /// validation, in tree order.
    /// <https://html.spec.whatwg.org/multipage/form-control-infrastructure.html#statically-validate-the-constraints>
    pub(crate) fn invalid_controls(
        &self,
        doc: &Document,
        form: NodeId,
        cx: &ValidityCx,
    ) -> Vec<NodeId> {
        let groups = self.radio_groups(doc);
        cx.begin_pass();
        doc.shadow_including_descendants(doc.shadow_including_root(form))
            .filter(|&n| {
                self.is_invalid_custom(doc, n, form)
                    || self.owner(n) == Some(form)
                        && self.get(n).is_some_and(|s| {
                            !s.barred && self.is_invalid(doc, n, s, cx, Some(&groups))
                        })
            })
            .collect()
    }

    /// True if control `node` is a candidate for constraint validation
    /// that fails it.
    pub(crate) fn is_node_invalid(&self, doc: &Document, node: NodeId, cx: &ValidityCx) -> bool {
        cx.begin_pass();
        self.get(node)
            .is_some_and(|s| !s.barred && self.is_invalid(doc, node, s, cx, None))
    }

    /// The radio button groups that have a checked radio button, and the
    /// groups that have a `required` radio button.
    fn radio_groups<'a>(&self, doc: &'a Document) -> RadioGroups<'a> {
        let mut groups = RadioGroups::default();
        for (&node, state) in &self.controls {
            if state.ty != ControlType::Input(InputType::Radio) {
                continue;
            }
            let Some(key) = self.radio_key(doc, node) else {
                continue;
            };
            if state.checked {
                groups.checked.insert(key);
            }
            if doc.element(node).is_some_and(|e| e.has_attr("required")) {
                groups.required.insert(key);
            }
        }
        groups
    }

    /// True if `node`, a radio button, is missing a value: a button of its
    /// group is `required` and none is checked
    /// (<https://html.spec.whatwg.org/multipage/form-control-infrastructure.html#suffering-from-being-missing>).
    /// A button without a name is in no group and is never missing
    /// (measured in Chromium). With `groups` the answer comes from the
    /// precomputed groups, else from a scan of the controls. False for
    /// other controls.
    fn radio_missing(
        &self,
        doc: &Document,
        node: NodeId,
        state: &ControlState,
        groups: Option<&RadioGroups<'_>>,
    ) -> bool {
        if state.ty != ControlType::Input(InputType::Radio) {
            return false;
        }
        let Some(key) = self.radio_key(doc, node) else {
            return false;
        };
        if let Some(groups) = groups {
            return groups.required.contains(&key) && !groups.checked.contains(&key);
        }
        let (mut required, mut checked) = (false, false);
        for (&other, s) in &self.controls {
            if s.ty == ControlType::Input(InputType::Radio)
                && self.radio_key(doc, other) == Some(key)
            {
                checked |= s.checked;
                required |= doc.element(other).is_some_and(|e| e.has_attr("required"));
            }
        }
        required && !checked
    }

    /// The key of the radio button group of radio button `node`: its tree
    /// (the document or a shadow root: HTML "in the same tree"), its form
    /// owner and its name. `None` without a name (the button is alone in its
    /// group).
    fn radio_key<'a>(&self, doc: &'a Document, node: NodeId) -> Option<RadioKey<'a>> {
        let name = doc
            .element(node)
            .and_then(|e| e.attr("name"))
            .filter(|n| !n.is_empty())?;
        let tree = if doc.has_shadow_state() {
            doc.root(node)
        } else {
            NodeId::DOCUMENT
        };
        Some((tree, self.owner(node), name))
    }

    /// The radio button group of radio button `node`: the radio buttons
    /// with the same form owner and the same non-empty name, including
    /// `node`, in tree order.
    /// <https://html.spec.whatwg.org/multipage/input.html#radio-button-group>
    pub(crate) fn radio_group(&self, doc: &Document, node: NodeId) -> Vec<NodeId> {
        let Some(key) = self.radio_key(doc, node) else {
            return vec![node];
        };
        doc.shadow_including_descendants(NodeId::DOCUMENT)
            .filter(|&n| {
                self.control_type(n) == Some(ControlType::Input(InputType::Radio))
                    && self.radio_key(doc, n) == Some(key)
            })
            .collect()
    }
}

/// The radio button groups with a checked button and with a `required`
/// button.
#[derive(Default)]
struct RadioGroups<'a> {
    checked: HashSet<RadioKey<'a>>,
    required: HashSet<RadioKey<'a>>,
}

/// The key of a radio button group: the tree, the form owner, the name.
type RadioKey<'a> = (NodeId, Option<NodeId>, &'a str);

/// The state of a select after its DOM changed: an option that was in the
/// select keeps its selectedness and its dirtiness flag (the attribute
/// decides again only through a change of the `selected` attribute, which
/// the script runtime reports, or a reset). An inserted option gets the
/// selectedness of its attribute; a selected one makes the others
/// unselected (HTML "selectedness setting algorithm"). A select that
/// lost `multiple` keeps its first selected option (measured in
/// Chromium). The setting algorithm then runs if the options or
/// `multiple` changed, so that a drop-down always has a selected option,
/// but a selectedness of -1 that a script set stays over unrelated DOM
/// changes.
/// <https://html.spec.whatwg.org/multipage/form-elements.html#selectedness-setting-algorithm>
fn merge_options(
    doc: &Document,
    select: NodeId,
    state: &mut ControlState,
    previous: &ControlState,
    seeds: &Seeds,
) {
    let before: HashMap<NodeId, (bool, bool)> = previous
        .options
        .iter()
        .map(|o| (o.node, (o.selected, o.dirty)))
        .collect();
    let multiple = doc.element(select).is_some_and(|e| e.has_attr("multiple"));
    let mut inserted_selected = None;
    for (i, option) in state.options.iter_mut().enumerate() {
        if let Some(&(selected, dirty)) = before.get(&option.node) {
            option.selected = selected;
            option.dirty = dirty;
        } else {
            // An inserted option: what a script wrote to it, else its
            // attribute.
            (option.selected, option.dirty) = seeds.option(option.node).unwrap_or_else(|| {
                (
                    doc.element(option.node)
                        .is_some_and(|e| e.has_attr("selected")),
                    false,
                )
            });
            if option.selected {
                inserted_selected = Some(i);
            }
        }
    }
    if !multiple {
        let keep = inserted_selected.or_else(|| state.options.iter().position(|o| o.selected));
        if state.options.iter().filter(|o| o.selected).count() > 1 {
            for (i, option) in state.options.iter_mut().enumerate() {
                option.selected = Some(i) == keep;
            }
        }
    }
    let same_list = state.options.len() == previous.options.len()
        && state
            .options
            .iter()
            .zip(&previous.options)
            .all(|(a, b)| a.node == b.node);
    if !same_list || previous.multiple != multiple || previous.display_size != state.display_size {
        settle(doc, select, &mut state.options, &|n| {
            option_is_disabled(doc, n)
        });
    }
    state.multiple = multiple;
    state.dirty |= previous.dirty;
}

/// The state of a control whose `type` changed since the last build
/// (HTML "input type change"): between two types with a text field the
/// value stays and is sanitized for the new type; a value that the
/// sanitization changed stays changed (Chromium, measured: `abc` in a
/// field that became `number` is empty, also after it became `text`
/// again). A checkbox or radio button that a user or script changed keeps
/// its checkedness for the types that cannot show it
/// ([`Seeds`] keeps it, see `orphans_to_seeds`). True if a checkedness
/// stayed.
fn carry_type_change(
    doc: &Document,
    node: NodeId,
    state: &mut ControlState,
    previous: &ControlState,
) -> bool {
    state.scroll = previous.scroll;
    if previous.ty.is_checkable() && state.ty.is_checkable() && previous.dirty {
        state.checked = previous.checked;
        state.dirty = true;
        return true;
    }
    if !(previous.ty.is_text() && state.ty.is_text()) {
        return false;
    }
    let Some(e) = doc.element(node) else {
        return false;
    };
    let kept = sanitize_value(e, state.ty, previous.edit.text());
    if previous.dirty || kept != state.edit.text() {
        let max_len = state.edit.max_len();
        state.edit = previous.edit.clone();
        state.user_edited = previous.user_edited;
        state.edit.set_max_len(max_len);
        if kept != state.edit.text() {
            state.edit.replace_text(&kept);
        }
        state.dirty = true;
    }
    false
}

/// The value of a control with the state `state` as the `value` IDL
/// attribute returns it
/// (<https://html.spec.whatwg.org/multipage/input.html#dom-input-value>).
pub(crate) fn state_value(e: &ElementData, doc: &Document, state: &ControlState) -> String {
    match state.ty {
        // Chromium (measured): a number typed as `1.` has the value `1`.
        ControlType::Input(InputType::Number) => {
            let text = state.edit.text();
            let value = sanitize(e, InputType::Number, text);
            match text.strip_suffix('.') {
                Some(whole) if value.is_empty() && !whole.is_empty() => {
                    sanitize(e, InputType::Number, whole)
                }
                _ => value,
            }
        }
        ControlType::Input(t @ (InputType::Range | InputType::Color | InputType::Date(_))) => {
            sanitize(e, t, state.edit.text())
        }
        ControlType::Input(InputType::Checkbox | InputType::Radio) => {
            e.attr("value").unwrap_or("on").to_owned()
        }
        // The path is not for the page to see.
        ControlType::Input(InputType::File) => files::file_value(&state.files),
        ControlType::Input(t) if !t.is_text() => e.attr("value").unwrap_or("").to_owned(),
        ControlType::Button(_) => e.attr("value").unwrap_or("").to_owned(),
        ControlType::Select => state
            .options
            .iter()
            .find(|o| o.selected)
            .map(|o| option_value(doc, o.node))
            .unwrap_or_default(),
        _ => state.edit.text().to_owned(),
    }
}

/// The state of a control from its attributes and content. The form
/// owner and the disabled and barred flags are not set.
fn default_state(
    doc: &Document,
    node: NodeId,
    ty: ControlType,
    disabled: &DisabledElements,
) -> ControlState {
    let e = doc.element(node);
    let mut edit = if ty == ControlType::TextArea {
        TextEdit::multiline()
    } else {
        TextEdit::new()
    };
    edit.replace_text(&default_text(doc, node, ty));
    // The caret starts at the start: in Chromium (measured), text typed
    // after a label or a script focused the field goes before its value.
    edit.text_start(false);
    let has_max_len = match ty {
        ControlType::Input(t) => t.has_size(),
        other => other == ControlType::TextArea,
    };
    if has_max_len {
        let max_len = e
            .and_then(|e| e.attr("maxlength"))
            .and_then(parse_non_negative_u32)
            .map(|v| v as usize);
        edit.set_max_len(max_len);
    }
    ControlState {
        ty,
        edit,
        checked: e.is_some_and(|e| e.has_attr("checked")),
        checked_at: 0,
        scroll: Point::default(),
        options: if ty == ControlType::Select {
            select_options(doc, node, disabled)
        } else {
            Vec::new()
        },
        multiple: ty == ControlType::Select && e.is_some_and(|e| e.has_attr("multiple")),
        display_size: if ty == ControlType::Select {
            e.map_or(1, select::display_size)
        } else {
            0
        },
        owner: None,
        disabled: false,
        barred: false,
        user_edited: false,
        interacted: false,
        dirty: false,
        files: Rc::default(),
        date: None,
    }
}

/// The default value of a text field or text area: the sanitized `value`
/// attribute, or for a text area the child text content (the parser
/// already dropped a leading newline; line breaks are normalized to LF,
/// the API value).
pub(crate) fn default_text(doc: &Document, node: NodeId, ty: ControlType) -> String {
    match (ty, doc.element(node)) {
        (ControlType::TextArea, _) => normalize_newlines(&doc.text_content(node)),
        (ControlType::Input(t), Some(e)) => sanitize(e, t, e.attr("value").unwrap_or("")),
        _ => String::new(),
    }
}

/// The value of a text field or text area as a script's `value` is
/// stored: sanitized for an `input`, with LF line breaks for a text area.
pub(crate) fn sanitize_value(e: &ElementData, ty: ControlType, value: &str) -> String {
    match ty {
        ControlType::Input(t) => sanitize(e, t, value),
        _ => normalize_newlines(value),
    }
}

/// Replaces every CR LF pair and every other CR with LF.
/// <https://infra.spec.whatwg.org/#normalize-newlines>
fn normalize_newlines(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

/// True for elements whose `form` attribute names their form owner.
/// <https://html.spec.whatwg.org/multipage/forms.html#category-listed>
fn is_listed(e: &ElementData) -> bool {
    e.is_html()
        && matches!(
            &**e.local_name(),
            "button" | "fieldset" | "input" | "object" | "output" | "select" | "textarea"
        )
        || e.is_form_associated()
}

/// The form owner of a form-associated element: the form that its `form`
/// attribute names (looked up in `ids`, or in the element's shadow tree),
/// else the form that the parser associated with it, else its nearest
/// `form` ancestor (in its own tree: the ancestors stop at a shadow root).
/// <https://html.spec.whatwg.org/multipage/form-control-infrastructure.html#reset-the-form-owner>
fn form_owner(
    doc: &Document,
    node: NodeId,
    by_id: impl Fn(&str) -> Option<NodeId>,
) -> Option<NodeId> {
    let e = doc.element(node)?;
    let is_form = |n: NodeId| doc.is_html_element(n, &local_name!("form"));
    if is_listed(e)
        && let Some(id) = e.attr("form")
        && doc.is_connected(node)
    {
        let root = doc.root(node);
        let found = if root == NodeId::DOCUMENT {
            by_id(id)
        } else {
            doc.get_element_by_id(root, id)
        };
        return found.filter(|&f| is_form(f));
    }
    if let Some(form) = e
        .parser_form
        .filter(|&f| is_form(f) && in_window_document(doc, f))
    {
        return Some(form);
    }
    doc.ancestors(node).find(|&n| is_form(n))
}

/// The form owner of `node` now, without the table of ids that a rebuild
/// computes (one lookup by `id`).
pub(crate) fn current_owner(doc: &Document, node: NodeId) -> Option<NodeId> {
    form_owner(doc, node, |id| doc.element_by_id(id))
}

/// True if the control `node` is barred from constraint validation (not a
/// candidate, `willValidate` is false): disabled, a button that does not
/// submit, `hidden` and `image` inputs, an input or text area with a
/// `readonly` attribute (Chromium, measured: also a checkbox), or a
/// descendant of a `datalist`.
/// <https://html.spec.whatwg.org/multipage/form-control-infrastructure.html#barred-from-constraint-validation>
fn is_barred(
    doc: &Document,
    node: NodeId,
    e: &ElementData,
    ty: ControlType,
    disabled: bool,
) -> bool {
    disabled
        || (ty.is_button() && !ty.is_submit_button())
        || matches!(ty, ControlType::Input(InputType::Hidden | InputType::Image))
        || (matches!(ty, ControlType::Input(_) | ControlType::TextArea) && e.has_attr("readonly"))
        || in_datalist(doc, node)
}

/// True if `node` has a `datalist` ancestor: such a control is barred
/// from constraint validation and is not submitted.
fn in_datalist(doc: &Document, node: NodeId) -> bool {
    doc.ancestors(node)
        .any(|a| doc.is_html_element(a, &local_name!("datalist")))
}

/// True if `node` is connected to the window's document: its
/// shadow-including root is `NodeId::DOCUMENT` (not detached, not in a
/// template or another document of the arena; a node in a connected shadow
/// tree counts).
fn in_window_document(doc: &Document, node: NodeId) -> bool {
    doc.get(node).is_some() && doc.shadow_including_root(node) == NodeId::DOCUMENT
}

/// The control that a `label` element labels: the element its `for`
/// attribute names, else its first labelable descendant.
/// <https://html.spec.whatwg.org/multipage/forms.html#labeled-control>
pub(crate) fn labeled_control(doc: &Document, label: NodeId) -> Option<NodeId> {
    let e = doc.element(label)?;
    let labelable = |n: NodeId| {
        doc.element(n).is_some_and(|e| {
            e.is_html()
                && match &**e.local_name() {
                    "input" => InputType::of(e) != InputType::Hidden,
                    "button" | "meter" | "output" | "progress" | "select" | "textarea" => true,
                    _ => e.is_form_associated(),
                }
        })
    };
    if let Some(id) = e.attr("for") {
        return doc.element_by_id(id).filter(|&n| labelable(n));
    }
    doc.descendants(label).skip(1).find(|&n| labelable(n))
}

/// The characters of `text` that a number field accepts (as Chromium):
/// digits, signs, the decimal point and exponents.
pub(crate) fn number_characters(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use swb_dom::parse_html;

    fn id(doc: &Document, id: &str) -> NodeId {
        doc.element_by_id(id).expect("element exists")
    }

    #[test]
    fn default_values_are_sanitized() {
        let doc = parse_html(
            "<input id=t value='a&#10;b'><input id=u type=url value=' x '>\
             <input id=n type=number value=abc><input id=n2 type=number value='-1.5e3'>\
             <input id=c type=checkbox><textarea id=ta>\nline&#13;&#10;two</textarea>\
             <input id=r type=range><input id=r2 type=range min=10 max=20 value=x>\
             <input id=col type=color value=#ABCDEF><input id=col2 type=color value=red>",
        );
        let forms = Forms::new(&doc);
        let value = |name: &str| forms.value(&doc, id(&doc, name)).expect("a control");
        assert_eq!(value("t"), "ab");
        assert_eq!(value("u"), "x");
        assert_eq!(value("n"), "");
        assert_eq!(value("n2"), "-1.5e3");
        assert_eq!(value("c"), "on");
        assert_eq!(value("ta"), "line\ntwo");
        assert_eq!(value("r"), "50");
        assert_eq!(value("r2"), "15");
        assert_eq!(value("col"), "#abcdef");
        assert_eq!(value("col2"), "#000000");
    }

    #[test]
    fn range_values_are_clamped_and_stepped() {
        let doc = parse_html(
            "<input id=a type=range value=500><input id=b type=range min=20 value=3>\
             <input id=c type=range min=1 max=10 step=3>\
             <input id=d type=range min=0 max=1 step=0.25 value=0.6>\
             <input id=e type=range max=1 step=any value=0.3333>\
             <input id=f type=range min=10 max=5 value=1>\
             <input id=g type=range value=10.0><input id=h type=range value=1e1>\
             <input id=i type=range max=1 step=0.25 value=0.6>",
        );
        let forms = Forms::new(&doc);
        let value = |name: &str| forms.value(&doc, id(&doc, name)).expect("a control");
        assert_eq!(value("a"), "100");
        assert_eq!(value("b"), "20");
        // The default is the middle, rounded to the step: 1, 4, 7, 10.
        assert_eq!(value("c"), "7");
        assert_eq!(value("d"), "0.5");
        assert_eq!(value("e"), "0.3333");
        // `max` below `min` counts as `min`.
        assert_eq!(value("f"), "10");
        assert_eq!(value("g"), "10");
        assert_eq!(value("h"), "10");
        // Without `min` the step base is the `value` attribute, so it is on a step (measured in
        // Chromium 148, probe `dom-control-members`, case `step-more`).
        assert_eq!(value("i"), "0.6");
    }

    #[test]
    fn the_last_checked_radio_button_of_a_group_wins() {
        let doc = parse_html(
            "<form><input id=a type=radio name=r checked><input id=b type=radio name=r checked>\
             <input id=c type=radio name=other checked></form>\
             <input id=d type=radio name=r checked>",
        );
        let mut forms = Forms::new(&doc);
        let checked = |forms: &Forms, name: &str| forms.checked(id(&doc, name)) == Some(true);
        assert!(!checked(&forms, "a"));
        assert!(checked(&forms, "b"));
        assert!(checked(&forms, "c"));
        // Another form owner: another group.
        assert!(checked(&forms, "d"));
        forms.set_checked(&doc, id(&doc, "a"), true);
        assert!(checked(&forms, "a") && !checked(&forms, "b") && checked(&forms, "d"));
    }

    #[test]
    fn select_options_and_values() {
        let doc = parse_html(
            "<select id=s><option disabled>x</option><option id=o2 value=v2> Two  words </option>\
             <optgroup label=g><option id=o3 label=L3>3</option></optgroup></select>\
             <select id=m><option selected>a</option><option selected>b</option></select>",
        );
        let mut forms = Forms::new(&doc);
        let s = id(&doc, "s");
        // The first option that is not disabled is selected.
        assert_eq!(forms.value(&doc, s).as_deref(), Some("v2"));
        assert_eq!(forms.checked(id(&doc, "o2")), Some(true));
        let control = forms.layout_control(&doc, s, None).expect("a control");
        assert_eq!(control.text, "Two words");
        assert_eq!(control.options, ["x", "Two words", "    L3"]);
        assert!(forms.select_option(s, 2));
        assert!(!forms.select_option(s, 99));
        assert_eq!(forms.value(&doc, s).as_deref(), Some("3"));
        // Two selected options in a drop-down: the last one stays.
        assert_eq!(forms.value(&doc, id(&doc, "m")).as_deref(), Some("b"));
    }

    #[test]
    fn form_owners() {
        let doc = parse_html(
            "<form id=f1><input id=a><input id=b form=f2></form><form id=f2></form>\
             <input id=c form=nothing><table><form id=f3><tr><td><input id=d></td></tr></form></table>",
        );
        let forms = Forms::new(&doc);
        let owner = |name: &str| forms.owner(id(&doc, name));
        assert_eq!(owner("a"), Some(id(&doc, "f1")));
        assert_eq!(owner("b"), Some(id(&doc, "f2")));
        assert_eq!(owner("c"), None);
        assert_eq!(owner("d"), Some(id(&doc, "f3")));
    }

    /// A script that moves a control (HTML "reset the form owner"): the
    /// owner comes from the new ancestors, not from the parser's pointer.
    #[test]
    fn a_moved_control_gets_the_owner_of_its_new_ancestors() {
        let mut doc = parse_html(
            "<form id=f1><table><tr><td><input id=a></td></tr></table></form>\
             <form id=f2><div id=d></div></form><div id=out></div>",
        );
        let (a, d, out) = (id(&doc, "a"), id(&doc, "d"), id(&doc, "out"));
        assert_eq!(Forms::new(&doc).owner(a), Some(id(&doc, "f1")));
        doc.append_child(d, a).expect("a valid insertion");
        assert_eq!(Forms::new(&doc).owner(a), Some(id(&doc, "f2")));
        doc.append_child(out, a).expect("a valid insertion");
        assert_eq!(Forms::new(&doc).owner(a), None);
    }

    /// A removal clears the parser's pointer, so a later insertion of the
    /// detached control (which does not walk its subtree) sees the owner
    /// of its new ancestors; so does an insertion of a wrapper that holds
    /// the control.
    #[test]
    fn a_removed_control_loses_the_parser_pointer() {
        let mut doc = parse_html(
            "<form id=f1><table><tr><td><input id=a><b id=w><input id=c></b></td></tr></table>\
             </form><form id=f2><div id=d></div></form>",
        );
        let (a, c, w, d) = (id(&doc, "a"), id(&doc, "c"), id(&doc, "w"), id(&doc, "d"));
        let td = doc.parent(w).expect("w has a parent");
        doc.remove(a);
        doc.remove_child(td, w).expect("w is a child of td");
        doc.append_child(d, a).expect("a valid insertion");
        assert_eq!(Forms::new(&doc).owner(a), Some(id(&doc, "f2")));
        assert_eq!(Forms::new(&doc).owner(c), None);
        doc.append_child(d, w).expect("a valid insertion");
        assert_eq!(Forms::new(&doc).owner(c), Some(id(&doc, "f2")));
    }

    #[test]
    fn reset_restores_defaults() {
        let doc = parse_html(
            "<form id=f><input id=t value=x><input id=c type=checkbox checked>\
             <select id=s><option>a</option><option selected>b</option></select></form>",
        );
        let mut forms = Forms::new(&doc);
        let (t, c, s) = (id(&doc, "t"), id(&doc, "c"), id(&doc, "s"));
        forms.get_mut(t).expect("t").edit.insert("yz");
        forms.set_checked(&doc, c, false);
        forms.select_option(s, 0);
        let _ = forms.reset(&doc, id(&doc, "f"));
        assert_eq!(forms.value(&doc, t).as_deref(), Some("x"));
        assert_eq!(forms.checked(c), Some(true));
        assert_eq!(forms.value(&doc, s).as_deref(), Some("b"));
        assert_eq!(forms.owner(t), Some(id(&doc, "f")));
    }

    #[test]
    fn style_states_follow_the_state() {
        let doc = parse_html(
            "<input id=p placeholder=x><input id=r required value=v><input id=c type=checkbox>\
             <input id=ro readonly required><input id=sb type=submit><input id=b type=button>",
        );
        let mut forms = Forms::new(&doc);
        let cx = ValidityCx::default();
        let states = forms.element_states(&doc, &HashSet::new(), &cx);
        let (p, r, c) = (id(&doc, "p"), id(&doc, "r"), id(&doc, "c"));
        assert!(states[&p].contains(ElementState::PLACEHOLDER_SHOWN));
        assert!(states[&r].contains(ElementState::VALID));
        assert!(!states[&c].contains(ElementState::CHECKED));
        // Barred from validation: neither valid nor invalid.
        let neither = ElementState::VALID | ElementState::INVALID;
        assert!(!states[&id(&doc, "ro")].intersects(neither));
        assert!(!states[&id(&doc, "b")].intersects(neither));
        assert!(states[&id(&doc, "sb")].contains(ElementState::VALID));
        forms.get_mut(p).expect("p").edit.insert("a");
        forms.get_mut(r).expect("r").edit.select_all();
        forms.get_mut(r).expect("r").edit.delete_selection();
        forms.set_checked(&doc, c, true);
        let states = forms.element_states(&doc, &HashSet::new(), &cx);
        assert!(!states[&p].contains(ElementState::PLACEHOLDER_SHOWN));
        assert!(states[&r].contains(ElementState::INVALID));
        assert!(states[&c].contains(ElementState::CHECKED));
    }

    #[test]
    fn required_selects_and_the_placeholder_label_option() {
        let doc = parse_html(
            "<form id=f><select id=a required><option value=''>Pick</option><option>x</option></select>\
             <select id=b required><option>first</option><option value=''>empty</option></select>\
             <select id=c required><optgroup><option value=''>in group</option></optgroup></select></form>",
        );
        let mut forms = Forms::new(&doc);
        let f = id(&doc, "f");
        let cx = ValidityCx::default();
        assert_eq!(forms.invalid_controls(&doc, f, &cx), [id(&doc, "a")]);
        forms.select_option(id(&doc, "b"), 1);
        // An empty value that is not the placeholder label option is fine.
        assert_eq!(forms.invalid_controls(&doc, f, &cx), [id(&doc, "a")]);
        forms.select_option(id(&doc, "a"), 1);
        assert_eq!(forms.invalid_controls(&doc, f, &cx), Vec::<NodeId>::new());
    }

    #[test]
    fn required_text_areas_dates_and_radio_groups() {
        let doc = parse_html(
            "<form id=f><textarea id=t required></textarea><input id=d type=date required>\
             <input id=r1 type=radio name=g><input id=r2 type=radio name=g required>\
             <input id=c type=color required></form>",
        );
        let mut forms = Forms::new(&doc);
        let f = id(&doc, "f");
        let ids = |ids: &[&str]| ids.iter().map(|i| id(&doc, i)).collect::<Vec<_>>();
        let cx = ValidityCx::default();
        // `required` on one button makes the whole group required.
        assert_eq!(
            forms.invalid_controls(&doc, f, &cx),
            ids(&["t", "d", "r1", "r2"])
        );
        forms.set_checked(&doc, id(&doc, "r1"), true);
        assert_eq!(forms.invalid_controls(&doc, f, &cx), ids(&["t", "d"]));
    }

    #[test]
    fn labels() {
        let doc = parse_html(
            "<label id=l1 for=b>x</label><label id=l2><input type=hidden><span><input id=a></span></label>\
             <input id=b>",
        );
        assert_eq!(labeled_control(&doc, id(&doc, "l1")), Some(id(&doc, "b")));
        assert_eq!(labeled_control(&doc, id(&doc, "l2")), Some(id(&doc, "a")));
    }

    #[test]
    fn a_rebuild_keeps_what_the_user_changed() {
        let mut doc = parse_html(
            "<form id=f><input id=t value=a><input id=u value=b>\
             <input id=c type=checkbox checked><input id=d type=checkbox>\
             <select id=s><option>x</option><option id=y>y</option></select></form>",
        );
        let mut forms = Forms::new(&doc);
        let (typed, other, unchecked, checked, select) = (
            id(&doc, "t"),
            id(&doc, "u"),
            id(&doc, "c"),
            id(&doc, "d"),
            id(&doc, "s"),
        );
        // The user types into `t`, unchecks `c` and selects `y`.
        let state = forms.get_mut(typed).expect("t");
        state.edit.text_end(false);
        state.edit.insert("!");
        state.dirty = true;
        forms.set_checked(&doc, unchecked, false);
        forms.select_option(select, 1);
        // Scripts change the defaults of all of them.
        for (node, name, value) in [
            (typed, "value", "new"),
            (other, "value", "new"),
            (unchecked, "checked", ""),
            (checked, "checked", ""),
            (other, "disabled", ""),
        ] {
            doc.set_attr(node, name, value).unwrap();
        }
        let forms = Forms::rebuild(&forms, &doc, &Seeds::default());
        assert_eq!(forms.value(&doc, typed).as_deref(), Some("a!"));
        assert_eq!(forms.value(&doc, other).as_deref(), Some("new"));
        assert!(forms.is_disabled(other));
        assert_eq!(
            (forms.checked(unchecked), forms.checked(checked)),
            (Some(false), Some(true))
        );
        assert_eq!(forms.value(&doc, select).as_deref(), Some("y"));
        // A reset clears the dirty flags.
        let mut forms = forms;
        let _ = forms.reset(&doc, id(&doc, "f"));
        doc.set_attr(typed, "value", "newer").unwrap();
        let forms = Forms::rebuild(&forms, &doc, &Seeds::default());
        assert_eq!(forms.value(&doc, typed).as_deref(), Some("newer"));
    }

    /// The rebuild as the document runs it: the new state, then the seeds.
    fn rebuilt(old: &Forms, doc: &Document, seeds: &mut Seeds) -> Forms {
        let mut forms = Forms::rebuild(old, doc, seeds);
        forms.merge_seeds(old, doc, seeds);
        forms
    }

    /// The dirtiness flag is per option: a `selected` attribute that
    /// appears on an option that no script or user touched decides the
    /// selection of its select, one that appears on a dirty option does not.
    #[test]
    fn the_dirtiness_flag_of_an_option_decides_what_the_attribute_does() {
        let mut doc =
            parse_html("<select id=s><option id=a>a<option id=b selected>b<option id=c>c</select>");
        let mut seeds = Seeds::default();
        let mut forms = Forms::new(&doc);
        let s = id(&doc, "s");
        assert!(forms.select_option(s, 0));
        // Only the option that the user chose is dirty.
        let dirty: Vec<bool> = forms
            .get(s)
            .unwrap()
            .options
            .iter()
            .map(|o| o.dirty)
            .collect();
        assert_eq!(dirty, [true, false, false]);
        // A rebuild keeps the selection, also after `b` lost its attribute.
        doc.remove_attr(id(&doc, "b"), "selected");
        forms = rebuilt(&forms, &doc, &mut seeds);
        assert_eq!(forms.value(&doc, s).as_deref(), Some("a"));
        // The options keep their flags over the rebuild; a reset clears them.
        let dirty: Vec<bool> = forms
            .get(s)
            .unwrap()
            .options
            .iter()
            .map(|o| o.dirty)
            .collect();
        assert_eq!(dirty, [true, false, false]);
        let _ = forms.reset(&doc, NodeId::DOCUMENT);
        assert_eq!(forms.value(&doc, s).as_deref(), Some("a"));
    }

    /// An option that the select gets later is selected by its attribute
    /// and makes the others unselected; one that the setting algorithm
    /// needs is picked only when none is selected.
    #[test]
    fn an_inserted_selected_option_wins_and_a_select_keeps_no_selection() {
        let mut doc = parse_html(
            "<select id=s><option>a<option id=b>b</select><div id=d><option id=x selected>x</option></div>",
        );
        let mut seeds = Seeds::default();
        let mut forms = Forms::new(&doc);
        let s = id(&doc, "s");
        forms.select_option(s, 1);
        doc.append_child(s, id(&doc, "x")).unwrap();
        forms = rebuilt(&forms, &doc, &mut seeds);
        let selected: Vec<bool> = forms
            .get(s)
            .unwrap()
            .options
            .iter()
            .map(|o| o.selected)
            .collect();
        assert_eq!(selected, [false, false, true]);
        // No option selected (a script set the index to -1): an unrelated
        // change of the DOM leaves it so.
        for option in &mut forms.get_mut(s).unwrap().options {
            option.selected = false;
        }
        doc.set_attr(id(&doc, "d"), "title", "unrelated").unwrap();
        forms = rebuilt(&forms, &doc, &mut seeds);
        assert!(forms.get(s).unwrap().options.iter().all(|o| !o.selected));
    }

    /// A change of the `type` keeps the value (sanitized for the new
    /// type, also when it is sanitized away) and the dirty checkedness of
    /// a checkbox, for types that cannot show it.
    #[test]
    fn a_type_change_carries_the_value_and_the_checkedness() {
        let mut doc = parse_html(
            "<input id=t value=abc><input id=c type=checkbox><input id=p type=password>",
        );
        let mut seeds = Seeds::default();
        let mut forms = Forms::new(&doc);
        let (t, c, p) = (id(&doc, "t"), id(&doc, "c"), id(&doc, "p"));
        forms.set_checked(&doc, c, true);
        forms.get_mut(p).unwrap().edit.insert("secret");
        forms.get_mut(p).unwrap().dirty = true;
        doc.set_attr(t, "type", "number").unwrap();
        doc.set_attr(c, "type", "text").unwrap();
        doc.set_attr(p, "type", "text").unwrap();
        forms = rebuilt(&forms, &doc, &mut seeds);
        // `abc` is not a number; it stays empty in `text` again.
        assert_eq!(forms.value(&doc, t).as_deref(), Some(""));
        assert_eq!(forms.value(&doc, p).as_deref(), Some("secret"));
        doc.set_attr(t, "type", "text").unwrap();
        doc.set_attr(c, "type", "checkbox").unwrap();
        forms = rebuilt(&forms, &doc, &mut seeds);
        assert_eq!(forms.value(&doc, t).as_deref(), Some(""));
        // The checkedness went to the seeds and came back.
        assert_eq!(forms.checked(c), Some(true));
    }

    /// A checked radio button that moves to another form is the newest of
    /// its new group.
    #[test]
    fn a_moved_radio_button_wins_its_new_group() {
        let mut doc = parse_html(
            "<form id=f><input type=radio name=g id=a></form>\
             <form id=h><input type=radio name=g id=b></form>",
        );
        let mut seeds = Seeds::default();
        let mut forms = Forms::new(&doc);
        let (a, b, h) = (id(&doc, "a"), id(&doc, "b"), id(&doc, "h"));
        forms.set_checked(&doc, a, true);
        forms.set_checked(&doc, b, true);
        doc.append_child(h, a).unwrap();
        forms = rebuilt(&forms, &doc, &mut seeds);
        assert_eq!(
            (forms.checked(a), forms.checked(b)),
            (Some(true), Some(false))
        );
    }

    #[test]
    fn implicit_submission_types() {
        assert!(InputType::Date(DateType::Time).blocks_implicit_submission());
        assert!(!InputType::Range.blocks_implicit_submission());
        assert!(!InputType::Color.blocks_implicit_submission());
        assert!(!InputType::Checkbox.blocks_implicit_submission());
    }
}
