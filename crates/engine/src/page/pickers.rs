//! The panels for dates, times and colors, which the front end shows on macOS
//! ([`Page::set_shows_pickers`], [`Page::take_picker_request`], [`Page::take_picker_end`],
//! [`Page::give_picked`]; ADR 0195). Without them only the keys change a date, and nothing
//! changes a color.
//!
//! A panel opens for a click on the icon of a date field, for Space in it, for a click on
//! a color field or its label, and for `showPicker()`: only after a click or a key of the
//! user, and once for each.
//! <https://html.spec.whatwg.org/multipage/input.html#show-the-picker,-if-applicable>

use swb_dom::NodeId;
use swb_layout::Rect;
use swb_net::ClientId;
use swb_style::FIELD_PARTS;

use super::Page;
use crate::forms::{ControlType, DateType, InputType, color, numbers, sanitize_value};
use crate::frames::FrameId;

/// What the front end shows.
#[derive(Clone, Debug, PartialEq)]
pub struct PickerRequest {
    /// The number of this request, for the answers ([`Page::give_picked`]).
    pub id: u32,
    /// The field, in the viewport of the page (CSS px).
    pub rect: Rect,
    /// The panel.
    pub kind: PickerKind,
}

/// The panel of a [`PickerRequest`].
#[derive(Clone, Debug, PartialEq)]
pub enum PickerKind {
    /// A color: red, green and blue.
    Color([u8; 3]),
    /// A date, a time or both.
    Date(DatePicker),
}

/// A panel for a date or a time. The times are in ms since 1970 in UTC, whatever the time
/// zone of the user is: the fields of a page have none.
#[derive(Clone, Debug, PartialEq)]
pub struct DatePicker {
    /// It has days. The day that the user picks stands for its week or month in a field
    /// for those.
    pub day: bool,
    /// It has a time of day.
    pub time: bool,
    /// What is selected; `None` for an empty field.
    pub value: Option<f64>,
    /// The first time that the page takes.
    pub min: Option<f64>,
    /// The last time that the page takes.
    pub max: Option<f64>,
}

/// What the user did in a panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Picked {
    /// They picked a color; the panel stays open.
    Color([u8; 3]),
    /// They picked a time, in the unit of [`DatePicker`].
    Time(f64),
    /// They emptied the field.
    Nothing,
    /// The panel closed.
    Closed,
}

/// The panels of a page.
#[derive(Debug, Default)]
pub(super) struct Pickers {
    enabled: bool,
    /// The field that asks, and the client of its document.
    asked: Option<Target>,
    /// The panel that the front end shows.
    shown: Option<Shown>,
    /// The number of the last request.
    last: u32,
}

type Target = (FrameId, ClientId, NodeId);

impl Pickers {
    /// The fields of `frame` that wait for an answer.
    pub(super) fn waiting_fields(&self, frame: FrameId) -> impl Iterator<Item = NodeId> + '_ {
        let shown = self.shown.as_ref().map(|shown| &shown.target);
        let targets = self.asked.iter().chain(shown);
        targets
            .filter(move |(of, ..)| *of == frame)
            .map(|(_, _, node)| *node)
    }
}

/// A panel that the front end shows.
#[derive(Clone, Copy, Debug)]
struct Shown {
    /// The number of its request.
    id: u32,
    target: Target,
    /// Where the field was when it opened.
    place: Rect,
    /// The color changed since then: `change` follows when the panel closes.
    changed: bool,
}

impl Page {
    /// Says whether the front end shows the panels for dates and colors. Off by default.
    pub fn set_shows_pickers(&mut self, enabled: bool) {
        self.pickers.enabled = enabled;
    }

    /// True if the date or color field `node` of the active document can have a panel: the
    /// user can change it.
    fn has_panel(&self, node: NodeId) -> bool {
        let readonly = || {
            let element = self.document().and_then(|doc| doc.element(node));
            element.is_none_or(|e| e.has_attr("readonly"))
        };
        let fits = match self.control_type(node) {
            Some(ControlType::Input(InputType::Color)) => true,
            Some(ControlType::Input(InputType::Date(_))) => !readonly(),
            _ => false,
        };
        fits && !self.is_disabled(node)
    }

    /// The date or color field `node` of the active document asks for its panel. True if it
    /// opens.
    pub(super) fn ask_picker(&mut self, node: NodeId) -> bool {
        if !FIELD_PARTS || !self.pickers.enabled || !self.has_panel(node) {
            return false;
        }
        let (frame, now) = (self.active_frame, self.clock.now());
        let Some(client) = self.doc.as_deref().map(|doc| doc.client) else {
            return false;
        };
        if !self.frames.has_transient_activation(frame, now) {
            log::warn!("a panel for a date or a color needs a click or a key of the user");
            return false;
        }
        self.frames.activations.consume();
        self.pickers.asked = Some((frame, client, node));
        true
    }

    /// The panel that the page asks for. The front end shows it instead of the one before,
    /// and tells what the user does with [`Page::give_picked`].
    pub fn take_picker_request(&mut self) -> Option<PickerRequest> {
        let target = self.pickers.asked.take()?;
        let (frame, client, node) = target;
        let rect = self.control_rect(frame, client, node)?;
        let kind = self.in_frame(frame, |page| {
            let doc = page.doc.as_deref()?;
            let (element, state) = (doc.dom.element(node)?, doc.forms.value().get(node)?);
            let value = sanitize_value(element, state.ty, state.edit.text());
            let ControlType::Input(ty) = state.ty else {
                return None;
            };
            let kind = match ty {
                InputType::Color => {
                    let color = color(&value);
                    return Some(PickerKind::Color([color.r, color.g, color.b]));
                }
                InputType::Date(kind) => kind,
                _ => return None,
            };
            let time_of = |value: &str| match kind {
                DateType::Month => numbers::as_date(ty, value),
                _ => numbers::as_number(ty, value),
            };
            let limit = |name| time_of(element.attr(name)?);
            // Times can go over midnight, and a page can write any other two limits: a
            // panel cannot show such a range.
            let (min, max) = match (limit("min"), limit("max")) {
                (Some(min), Some(max)) if min > max => (None, None),
                limits => limits,
            };
            Some(PickerKind::Date(DatePicker {
                day: kind != DateType::Time,
                time: matches!(kind, DateType::Time | DateType::DateTimeLocal),
                value: time_of(&value),
                min,
                max,
            }))
        })??;
        self.end_picker();
        let id = self.pickers.last.wrapping_add(1);
        self.pickers.last = id;
        self.pickers.shown = Some(Shown {
            id,
            target,
            place: rect,
            changed: false,
        });
        Some(PickerRequest { id, rect, kind })
    }

    /// True once when the front end closes the panel of the last request: the user cannot
    /// change its field any more, or a date's panel is not at its field any more (the page
    /// scrolled).
    pub fn take_picker_end(&mut self) -> bool {
        let Some(shown) = self.pickers.shown else {
            return false;
        };
        let (frame, client, node) = shown.target;
        let stays = self.control_rect(frame, client, node).is_some_and(|rect| {
            let near = |a: f32, b: f32| (a - b).abs() <= 1.0;
            let place = shown.place;
            let field = self.in_frame(frame, |page| {
                page.has_panel(node).then(|| page.is_date(node))
            });
            field
                .flatten()
                .is_some_and(|date| !date || near(rect.x, place.x) && near(rect.y, place.y))
        });
        if !stays {
            self.end_picker();
        }
        !stays
    }

    /// The user did `picked` in the panel of the request `id`. After the next request, this
    /// does nothing.
    pub fn give_picked(&mut self, id: u32, picked: Picked) {
        let Some(shown) = self.pickers.shown.filter(|shown| shown.id == id) else {
            return;
        };
        let (frame, client, node) = shown.target;
        if picked == Picked::Closed {
            self.end_picker();
            return;
        }
        let changed = self.in_frame(frame, |page| {
            let same = page.doc.as_deref().is_some_and(|doc| doc.client == client);
            if !same || !page.has_panel(node) {
                return false;
            }
            match picked {
                Picked::Color(color) => return page.pick_color(node, color),
                Picked::Time(time) => page.pick_time(node, time),
                Picked::Nothing => {
                    page.change_date(node, |entry, _| entry.clear(true));
                }
                Picked::Closed => {}
            }
            false
        });
        // A listener may have ended the panel.
        if changed == Some(true)
            && let Some(shown) = self.pickers.shown.as_mut().filter(|shown| shown.id == id)
        {
            shown.changed = true;
        }
    }

    /// The panel is not there any more: a color that changed fires its `change`.
    fn end_picker(&mut self) {
        let Some(shown) = self.pickers.shown.take().filter(|shown| shown.changed) else {
            return;
        };
        let (frame, client, node) = shown.target;
        self.in_frame(frame, |page| {
            let same = page.doc.as_deref().is_some_and(|doc| doc.client == client);
            if same && !page.is_disabled(node) && page.script_input() {
                page.run_task(|script| script.value_events(node, &["change"]));
            }
        });
    }

    /// The user picked `color` for the color field `node`. True if it is another one.
    fn pick_color(&mut self, node: NodeId, [red, green, blue]: [u8; 3]) -> bool {
        if self.control_type(node) != Some(ControlType::Input(InputType::Color)) {
            return false;
        }
        let value = format!("#{red:02x}{green:02x}{blue:02x}");
        let changed = self
            .dom_and_forms()
            .is_some_and(|(doc, forms)| forms.set_by_user(doc, node, &value));
        if changed {
            self.control_changed();
            if self.script_input() {
                self.run_task(|script| script.value_events(node, &["input"]));
            }
        }
        changed
    }

    /// The user picked the time `time` for the date field `node`.
    fn pick_time(&mut self, node: NodeId, time: f64) {
        self.change_date(node, |entry, limits| entry.put(time, limits));
    }
}
