//! The list of a drop-down `select`, which the front end shows
//! ([`Page::set_shows_choices`], [`Page::take_choice_request`],
//! [`Page::give_choice`]). Without it the keyboard alone changes the selection.
//!
//! The list opens when the primary button goes down on the select, or for Space
//! and the arrows up and down, as the lists of macOS do, or for `showPicker()`.
//! <https://html.spec.whatwg.org/multipage/form-elements.html#the-select-element>

use swb_dom::{NodeId, local_name};
use swb_layout::{MAX_SELECT_OPTIONS, Rect};
use swb_net::ClientId;
use swb_style::Display;

use super::Page;
use crate::forms::{ControlType, option_label};
use crate::frames::FrameId;
use crate::input::{Key, Modifiers};

/// The most characters of a label in the list.
const MAX_LABEL: usize = 300;

/// What the front end shows.
#[derive(Clone, Debug, PartialEq)]
pub struct ChoiceRequest {
    /// The select, in the viewport of the page (CSS px).
    pub rect: Rect,
    /// The lines, from the top.
    pub items: Vec<ChoiceItem>,
}

/// A line of the list of a `select`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChoiceItem {
    /// An `option`.
    Option {
        /// The number for [`Page::give_choice`].
        index: usize,
        /// The text.
        label: String,
        /// False: the user cannot choose it.
        enabled: bool,
        /// It is selected now.
        selected: bool,
        /// It is in an `optgroup`.
        grouped: bool,
    },
    /// The label of an `optgroup`.
    Group(String),
    /// An `hr`.
    Separator,
}

/// The lists of the selects of a page.
#[derive(Debug, Default)]
pub(super) struct Choices {
    enabled: bool,
    /// The select that asks, and the client of its document.
    asked: Option<Target>,
    /// The select whose list the front end shows.
    shown: Option<Target>,
}

type Target = (FrameId, ClientId, NodeId);

impl Choices {
    /// The selects of `frame` that wait for an answer.
    pub(super) fn waiting_selects(&self, frame: FrameId) -> impl Iterator<Item = NodeId> + '_ {
        let targets = self.asked.iter().chain(&self.shown);
        targets
            .filter(move |(of, ..)| *of == frame)
            .map(|(_, _, node)| *node)
    }
}

impl Page {
    /// Says whether the front end shows the lists of selects. Off by default.
    pub fn set_shows_choices(&mut self, enabled: bool) {
        self.choices.enabled = enabled;
    }

    /// The select `node` of the active document opens its list. Returns true if it
    /// does. swb draws a list box (`multiple`, `size`) as a drop-down, so it has a list too.
    pub(super) fn ask_choice(&mut self, node: NodeId) -> bool {
        if !self.choices.enabled || self.control_type(node) != Some(ControlType::Select) {
            return false;
        }
        let Some(doc) = self.doc.as_deref() else {
            return false;
        };
        if self.is_disabled(node) {
            return false;
        }
        self.choices.asked = Some((self.active_frame, doc.client, node));
        true
    }

    /// A key that opens the list of the focused select `node` on macOS.
    pub(super) fn choice_key(&mut self, node: NodeId, key: &Key, modifiers: Modifiers) -> bool {
        let opens = key.is_char(' ') || matches!(key, Key::ArrowUp | Key::ArrowDown);
        opens && !modifiers.ctrl && !modifiers.meta && self.ask_choice(node)
    }

    /// The list that the page asks for. The front end shows it and answers with
    /// [`Page::give_choice`].
    pub fn take_choice_request(&mut self) -> Option<ChoiceRequest> {
        let (frame, client, node) = self.choices.asked.take()?;
        let rect = self.control_rect(frame, client, node)?;
        let items = self.in_frame(frame, |page| Some(items(page.doc.as_deref()?, node)))??;
        if items.is_empty() {
            return None;
        }
        self.choices.shown = Some((frame, client, node));
        Some(ChoiceRequest { rect, items })
    }

    /// Where the control `node` of the document of `client` in `frame` is, in the viewport
    /// of the page. `None` if that document is gone.
    pub(super) fn control_rect(
        &mut self,
        frame: FrameId,
        client: ClientId,
        node: NodeId,
    ) -> Option<Rect> {
        let origin = self.frame_origin(frame)?;
        self.in_frame(frame, |page| {
            page.doc.as_deref().filter(|doc| doc.client == client)?;
            let rect = page.element_box(node)?;
            let scroll = page.scroll_position();
            Some(Rect {
                x: origin.x + rect.x - scroll.x,
                y: origin.y + rect.y - scroll.y,
                ..rect
            })
        })?
    }

    /// The user chose the option `index` of the list, or closed it (`None`).
    pub fn give_choice(&mut self, index: Option<usize>) {
        let (Some((frame, client, node)), Some(index)) = (self.choices.shown.take(), index) else {
            return;
        };
        self.in_frame(frame, |page| {
            let Some(doc) = page.doc.as_deref_mut().filter(|doc| doc.client == client) else {
                return;
            };
            let multiple = doc
                .dom
                .element(node)
                .is_some_and(|e| e.has_attr("multiple"));
            let forms = doc.forms.value_mut();
            let changed = if multiple {
                forms.toggle_option(node, index)
            } else {
                forms.select_option(node, index)
            };
            if changed {
                page.control_changed();
                if page.script_input() {
                    page.run_task(|script| script.select_changed(node));
                }
            }
        });
    }
}

fn items(doc: &crate::DocumentState, select: NodeId) -> Vec<ChoiceItem> {
    let Some(state) = doc.forms.value().get(select) else {
        return Vec::new();
    };
    let dom = &doc.dom;
    let hidden = |node| {
        let style = doc.styles().and_then(|styles| styles.get(node));
        style.is_some_and(|style| style.display == Display::None)
            || dom.element(node).is_some_and(|e| e.has_attr("hidden"))
    };
    let mut items = Vec::new();
    let mut choices = false;
    let mut options = state.options.iter().enumerate().peekable();
    for child in dom.element_children(select) {
        if items.len() >= MAX_SELECT_OPTIONS {
            break;
        }
        let shown = !hidden(child);
        if dom.is_html_element(child, &local_name!("hr")) && shown {
            items.push(ChoiceItem::Separator);
        } else if dom.is_html_element(child, &local_name!("optgroup")) && shown {
            let label = dom.element(child).and_then(|e| e.attr("label"));
            items.push(ChoiceItem::Group(line(label.unwrap_or_default())));
        }
        // The options are in tree order: those of this child come next.
        while let Some((index, option)) = options
            .next_if(|(_, option)| option.node == child || dom.parent(option.node) == Some(child))
        {
            if !shown || hidden(option.node) || items.len() >= MAX_SELECT_OPTIONS {
                continue;
            }
            choices = true;
            items.push(ChoiceItem::Option {
                index,
                label: line(&option_label(dom, option.node)),
                enabled: !swb_style::is_actually_disabled(dom, option.node),
                selected: option.selected,
                grouped: option.node != child,
            });
        }
    }
    if choices { items } else { Vec::new() }
}

/// One line for a menu.
fn line(label: &str) -> String {
    let words = label.split_whitespace().collect::<Vec<_>>().join(" ");
    words.chars().take(MAX_LABEL).collect()
}
