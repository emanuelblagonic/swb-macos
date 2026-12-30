//! The user's changes of a slider (`<input type=range>`): the pointer moves the thumb
//! (`input` events, and `change` at the release), keys step the value (both events).
//!
//! On macOS only ([`bars::ON`]).

use swb_layout::Point;
use swb_style::Direction;

use super::Page;
use crate::NodeId;
use crate::forms::{ControlType, InputType, bars};
use crate::input::{Key, Modifiers};

/// The width of the thumb (`swb-paint` draws it).
const THUMB: f32 = 16.0;

/// A press on a slider.
#[derive(Clone, Debug)]
pub(super) struct SliderPress {
    node: NodeId,
    /// The value before the press: `change` fires if it differs at the release.
    start: String,
    /// The distance of the pointer from the start of the thumb.
    grab: f32,
}

impl SliderPress {
    pub(super) fn node(&self) -> NodeId {
        self.node
    }
}

/// Where a slider is in the viewport.
struct Track {
    /// The start of the content box: its right edge in a right-to-left slider.
    start: f32,
    /// The way of the thumb.
    length: f32,
    rtl: bool,
}

impl Track {
    /// The distance of `x` from the start.
    fn distance(&self, x: f32) -> f32 {
        if self.rtl {
            self.start - x
        } else {
            x - self.start
        }
    }
}

impl Page {
    /// True if `node` is a slider that the user can move.
    pub(super) fn is_slider(&self, node: NodeId) -> bool {
        bars::ON
            && self.forms().and_then(|f| f.control_type(node))
                == Some(ControlType::Input(InputType::Range))
    }

    /// The numbers of slider `node`.
    fn slider(&self, node: NodeId) -> Option<bars::Slider> {
        let element = self.document()?.element(node)?;
        Some(bars::Slider::of(element, &self.control_value(node)?))
    }

    fn track(&mut self, node: NodeId) -> Option<Track> {
        let bounds = self.element_box(node)?;
        let scroll = self.doc.as_ref()?.scroll;
        let style = self.styles()?.get(node)?;
        // Percentages of the padding refer to the container; they count as nothing.
        let left = style.border_left_width + style.padding_left.resolve(0.0);
        let right = style.border_right_width + style.padding_right.resolve(0.0);
        let rtl = style.direction == Direction::Rtl;
        let width = (bounds.width - left - right).max(0.0);
        Some(Track {
            start: if rtl {
                bounds.right() - right - scroll.x
            } else {
                bounds.x + left - scroll.x
            },
            length: (width - THUMB).max(0.0),
            rtl,
        })
    }

    /// The primary button went down at `point` on slider `node`: the thumb goes there,
    /// unless the point is on it.
    pub(super) fn press_slider(&mut self, node: NodeId, point: Point) {
        let (Some(slider), Some(track)) = (self.slider(node), self.track(node)) else {
            return;
        };
        let thumb = track.length * slider.position() as f32;
        let offset = track.distance(point.x) - thumb;
        let grab = if (0.0..=THUMB).contains(&offset) {
            offset
        } else {
            THUMB / 2.0
        };
        let Some(start) = self.control_value(node) else {
            return;
        };
        self.input.slider = Some(SliderPress { node, start, grab });
        self.drag_slider(point);
    }

    /// The pointer moved to `point` with the button down on a slider. `None` if it is on
    /// none; true if the value changed.
    pub(super) fn drag_slider(&mut self, point: Point) -> Option<bool> {
        let press = self.input.slider.clone()?;
        // A script can make another control of the slider during the press, and a
        // dialog can take the release.
        if self.input.press.is_none() || !self.is_slider(press.node) {
            self.input.slider = None;
            return None;
        }
        let (Some(slider), Some(track)) = (self.slider(press.node), self.track(press.node)) else {
            return Some(false);
        };
        if track.length <= 0.0 || self.is_disabled(press.node) {
            return Some(false);
        }
        let position = (track.distance(point.x) - press.grab) / track.length;
        let value = slider.value_at(f64::from(position));
        Some(self.set_slider(press.node, &value, &["input"]))
    }

    /// The button went up: `change` fires if the press changed the value.
    pub(super) fn release_slider(&mut self) {
        if let Some(press) = self.input.slider.take()
            && self.control_value(press.node).as_ref() != Some(&press.start)
            && self.script_input()
        {
            self.run_task(|script| script.value_events(press.node, &["change"]));
        }
    }

    /// A key press on the focused slider `node`; `None` if it does not use the key.
    pub(super) fn slider_key(
        &mut self,
        node: NodeId,
        key: &Key,
        modifiers: Modifiers,
    ) -> Option<bool> {
        if modifiers.ctrl || modifiers.meta {
            return None;
        }
        if key == &Key::Enter {
            self.implicit_submission(node);
            return Some(true);
        }
        let rtl = self.track(node)?.rtl;
        let value = self.slider(node)?.value_for(key, rtl)?;
        self.set_slider(node, &value, &["input", "change"]);
        Some(true)
    }

    /// Gives slider `node` the value nearest to `value` and fires `events`. True if it
    /// changed.
    fn set_slider(&mut self, node: NodeId, value: &str, events: &[&'static str]) -> bool {
        let changed = self
            .dom_and_forms()
            .is_some_and(|(doc, forms)| forms.set_by_user(doc, node, value));
        if changed {
            self.control_changed();
            if self.script_input() {
                self.run_task(|script| script.value_events(node, events));
            }
        }
        changed
    }
}
