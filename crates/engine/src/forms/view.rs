//! What layout needs from the form controls: the kind of each control, the
//! text it shows (a password as bullets, the placeholder, a label, the
//! selected option), the caret and the scroll offset of its text.

use swb_dom::{Document, ElementData, NodeId, local_name, parse_non_negative_u32};
use swb_layout::{Control, ControlKind, FormControls, MAX_SELECT_OPTIONS, Point};

use swb_style::{FIELD_PARTS, Rgba};

use super::bars;
use super::dates::DateEntry;
use super::{
    ControlState, ControlType, Forms, InputType, normalize_newlines, option_label, sanitize_value,
};

/// The width of the spin buttons of a number field and of the cancel
/// button of a search field, which `field-sizing: content` keeps (measured
/// in Chromium 148, `fs-input-types`).
const INNER_BUTTON_WIDTH: f32 = 15.0;

/// The bullet that shows one character of a password.
const BULLET: char = '\u{2022}';

/// The layout view of the controls of a document.
pub(crate) struct LayoutControls<'a> {
    pub(crate) doc: &'a Document,
    pub(crate) forms: &'a Forms,
    pub(crate) focus: Option<NodeId>,
}

impl FormControls for LayoutControls<'_> {
    fn is_control(&self, node: NodeId) -> bool {
        self.forms
            .control_type(node)
            .is_some_and(|t| t != ControlType::Input(InputType::Hidden))
            || bars::is_bar(self.doc, node)
    }

    fn control(&self, node: NodeId) -> Option<Control> {
        bars::control(self.doc, node)
            .or_else(|| self.forms.layout_control(self.doc, node, self.focus))
    }
}

impl Forms {
    /// The control as layout sees it. `focus` is the focused element.
    pub(crate) fn layout_control(
        &self,
        doc: &Document,
        node: NodeId,
        focus: Option<NodeId>,
    ) -> Option<Control> {
        let state = self.get(node)?;
        let e = doc.element(node)?;
        let mut control = Control {
            kind: ControlKind::Button,
            text: String::new(),
            placeholder: false,
            options: Vec::new(),
            caret: None,
            focus: None,
            scroll: Point::default(),
            uncut: false,
            checked: state.checked,
            disabled: state.disabled,
            content_fit: None,
            spin: false,
            date: None,
            button: String::new(),
        };
        match state.ty {
            ControlType::Input(InputType::Hidden) => return None,
            ControlType::Input(InputType::Checkbox) => control.kind = ControlKind::Checkbox,
            ControlType::Input(InputType::Radio) => control.kind = ControlKind::Radio,
            ControlType::Input(InputType::Range) if bars::ON => {
                let position = bars::Slider::of(e, state.edit.text()).position() as f32;
                control.kind = ControlKind::Range { position };
            }
            ControlType::Input(InputType::Date(kind)) if FIELD_PARTS => {
                let entry = DateEntry::of(e, kind, state);
                control.kind = ControlKind::Date;
                control.date = Some(entry.field(focus == Some(node)));
            }
            ControlType::Input(InputType::Color) if FIELD_PARTS => {
                let value = sanitize_value(e, state.ty, state.edit.text());
                control.kind = ControlKind::Color(color(&value));
            }
            ControlType::Input(InputType::File) if FIELD_PARTS => {
                let many = e.has_attr("multiple");
                control.kind = ControlKind::File;
                control.content_fit = Some(0.0);
                let button = if many { "Choose files" } else { "Choose file" };
                button.clone_into(&mut control.button);
                control.text = match &*state.files {
                    [] => "No file chosen".to_owned(),
                    [file] => file.name.clone(),
                    files => format!("{} files", files.len()),
                };
            }
            ControlType::Input(t) if !t.is_text() => control.text = button_label(e, state, t),
            ControlType::Input(t) => {
                // `size` applies to some types only (Chromium ignores it
                // for numbers too).
                let size = if t.has_size() {
                    positive_attr(e, "size", 20)
                } else {
                    20
                };
                control.kind = ControlKind::TextField { size };
                control.spin = FIELD_PARTS && t == InputType::Number;
                // The types of `field-sizing: content` (the other types that
                // swb shows as text fields keep their size); a number field
                // and a search field keep room for their inner buttons.
                control.content_fit = match t {
                    InputType::Number | InputType::Search => Some(INNER_BUTTON_WIDTH),
                    InputType::Text
                    | InputType::Tel
                    | InputType::Url
                    | InputType::Email
                    | InputType::Password => Some(0.0),
                    _ => None,
                };
                text_view(
                    e,
                    state,
                    &mut control,
                    focus == Some(node),
                    self.reveal_focus,
                );
            }
            ControlType::TextArea => {
                control.kind = ControlKind::TextArea {
                    cols: positive_attr(e, "cols", 20),
                    rows: positive_attr(e, "rows", 2),
                };
                control.content_fit = Some(0.0);
                text_view(
                    e,
                    state,
                    &mut control,
                    focus == Some(node),
                    self.reveal_focus,
                );
                // A text area keeps its scroll position without the focus.
                control.scroll = state.scroll;
            }
            ControlType::Select => {
                control.kind = ControlKind::Select;
                control.content_fit = Some(0.0);
                select_view(doc, state, &mut control);
            }
            ControlType::Button(_) => control.kind = ControlKind::ButtonElement,
        }
        Some(control)
    }
}

/// The color `#rrggbb`; black for another text.
pub(crate) fn color(value: &str) -> Rgba {
    let number = u32::from_str_radix(value.trim_start_matches('#'), 16).unwrap_or(0);
    let [_, red, green, blue] = number.to_be_bytes();
    Rgba::rgb(red, green, blue)
}

/// The label of an `input` button.
///
/// Chromium shows a button and the name of the file beside it; here the name is on
/// the button.
fn button_label(e: &ElementData, state: &ControlState, ty: InputType) -> String {
    let label = match ty {
        InputType::Submit => e.attr("value").unwrap_or("Submit"),
        InputType::Reset => e.attr("value").unwrap_or("Reset"),
        InputType::Image => e
            .attr("alt")
            .or_else(|| e.attr("value"))
            .unwrap_or("Submit"),
        InputType::File => match &*state.files {
            [] if e.has_attr("multiple") => "Choose Files",
            [] => "Choose File",
            [file] => &file.name,
            files => return format!("{} files", files.len()),
        },
        _ => e.attr("value").unwrap_or(""),
    };
    label.to_owned()
}

/// Fills the text, placeholder, caret and scroll of a text control. Only
/// a focused control that can be edited has a caret. `reveal`: layout
/// scrolls the text so that the caret is visible ([`Forms::reveal_focus`]);
/// without it the text keeps its scroll offset.
fn text_view(
    e: &ElementData,
    state: &ControlState,
    control: &mut Control,
    focused: bool,
    reveal: bool,
) {
    let password = state.ty == ControlType::Input(InputType::Password);
    let shown = state.edit.shown_composition().filter(|_| focused);
    let (value, cursor) = shown.as_ref().map_or_else(
        || (state.edit.text(), state.edit.cursor()),
        |shown| (shown.text.as_str(), shown.caret),
    );
    if value.is_empty() {
        if let Some(placeholder) = e.attr("placeholder").filter(|p| !p.is_empty()) {
            control.text = if state.ty == ControlType::TextArea {
                normalize_newlines(placeholder)
            } else {
                placeholder.replace(['\r', '\n'], "")
            };
            control.placeholder = true;
        }
    } else if password {
        control.text = BULLET.to_string().repeat(value.chars().count());
    } else {
        value.clone_into(&mut control.text);
    }
    control.uncut = focused || (!control.placeholder && e.has_attr("readonly"));
    if !focused {
        return;
    }
    // With the placeholder shown, the caret is at the start, and the start
    // of the field stays visible.
    let cursor = if control.placeholder {
        0
    } else {
        display_offset(value, cursor, password)
    };
    if state.is_editable(e) && (shown.is_some() || state.edit.selection().is_empty()) {
        control.caret = Some(cursor);
    }
    control.scroll = state.scroll;
    if reveal {
        control.focus = Some(cursor);
    }
}

/// Fills the label and the option labels of a select. Options in an
/// `optgroup` are indented by four spaces (Chromium measures them so).
fn select_view(doc: &Document, state: &ControlState, control: &mut Control) {
    control.text = state
        .options
        .iter()
        .find(|o| o.selected)
        .map(|o| option_label(doc, o.node))
        .unwrap_or_default();
    control.options = state
        .options
        .iter()
        .take(MAX_SELECT_OPTIONS)
        .map(|o| {
            let label = option_label(doc, o.node);
            let in_group = doc
                .parent(o.node)
                .is_some_and(|p| doc.is_html_element(p, &local_name!("optgroup")));
            if in_group {
                format!("    {label}")
            } else {
                label
            }
        })
        .collect();
}

/// A positive integer attribute (`size`, `cols`, `rows`), or `default`.
fn positive_attr(e: &ElementData, name: &str, default: u32) -> u32 {
    e.attr(name)
        .and_then(parse_non_negative_u32)
        .filter(|&v| v > 0)
        .unwrap_or(default)
}

/// The offset in the shown text of byte offset `offset` of the value: the
/// same offset, or for a password the offset of the bullet of that
/// character.
pub(crate) fn display_offset(value: &str, offset: usize, password: bool) -> usize {
    if !password {
        return offset;
    }
    let chars = value.get(..offset).map_or(0, |v| v.chars().count());
    chars * BULLET.len_utf8()
}

/// The byte offset in the value of offset `offset` in the shown text (the
/// inverse of [`display_offset`]).
pub(crate) fn value_offset(value: &str, offset: usize, password: bool) -> usize {
    if !password {
        return value.floor_char_boundary(offset.min(value.len()));
    }
    let index = offset / BULLET.len_utf8();
    value
        .char_indices()
        .nth(index)
        .map_or(value.len(), |(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use swb_dom::parse_html;

    #[test]
    fn password_offsets() {
        assert_eq!(display_offset("aččb", 5, true), 9);
        assert_eq!(value_offset("aččb", 9, true), 5);
        assert_eq!(value_offset("ab", 99, true), 2);
        assert_eq!(value_offset("ač", 2, false), 1);
    }

    #[test]
    fn file_fields_name_their_files() {
        let doc = parse_html("<input id=one type=file><input id=many type=file multiple>");
        let mut forms = Forms::new(&doc);
        let file = |name: &str| crate::ChosenFile {
            name: name.to_owned(),
            content_type: String::new(),
            last_modified: 0,
            data: std::sync::Arc::default(),
        };
        for (id, names, button, text) in [
            ("one", &[][..], "Choose file", "No file chosen"),
            ("one", &["a b.txt"], "Choose file", "a b.txt"),
            ("many", &[], "Choose files", "No file chosen"),
            ("many", &["a.txt"], "Choose files", "a.txt"),
            ("many", &["a.txt", "b.txt"], "Choose files", "2 files"),
        ] {
            let node = doc.element_by_id(id).expect("the field");
            let files = names
                .iter()
                .map(|name| std::sync::Arc::new(file(name)))
                .collect();
            assert!(forms.set_files(&doc, node, files));
            let control = forms.layout_control(&doc, node, None).expect("a control");
            if FIELD_PARTS {
                assert_eq!(control.kind, ControlKind::File);
                assert_eq!(
                    (&*control.button, &*control.text),
                    (button, text),
                    "{names:?}"
                );
            } else {
                assert_eq!(control.kind, ControlKind::Button);
            }
        }
    }

    #[test]
    fn read_only_fields_have_no_caret() {
        let doc = parse_html("<input id=r readonly value=x><input id=e value=y type=password>");
        let mut forms = Forms::new(&doc);
        let r = doc.element_by_id("r").expect("r");
        let e = doc.element_by_id("e").expect("e");
        assert_eq!(
            forms.layout_control(&doc, r, Some(r)).expect("r").caret,
            None
        );
        // The caret starts at the start; at the end of a password, it is
        // after the bullet (3 bytes).
        let password = forms.layout_control(&doc, e, Some(e)).expect("e");
        assert_eq!(password.text, "\u{2022}");
        assert_eq!(password.caret, Some(0));
        forms.get_mut(e).expect("e").edit.text_end(false);
        let password = forms.layout_control(&doc, e, Some(e)).expect("e");
        assert_eq!(password.caret, Some(3));
    }
}
