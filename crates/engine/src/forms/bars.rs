//! Sliders (`<input type=range>`), `<progress>` and `<meter>`: the numbers that
//! layout draws, and the values that a pointer or a key gives a slider.
//!
//! On macOS only ([`ON`]): elsewhere a slider shows its value as text and the two
//! elements their content, as before the port.

use swb_dom::{Document, ElementData, NodeId, local_name};
use swb_layout::{Control, ControlKind, MeterLevel, Point};

use super::values::{format_range, range_bounds, range_step};
use crate::Key;

/// True if swb draws these controls.
pub(crate) const ON: bool = cfg!(target_os = "macos");

/// True if `node` is a `<progress>` or a `<meter>`.
pub(crate) fn is_bar(doc: &Document, node: NodeId) -> bool {
    ON && doc.element(node).is_some_and(|e| {
        e.is_html_named(&local_name!("progress")) || e.is_html_named(&local_name!("meter"))
    })
}

/// The control that a `<progress>` or a `<meter>` is for layout.
pub(crate) fn control(doc: &Document, node: NodeId) -> Option<Control> {
    let e = doc.element(node).filter(|_| is_bar(doc, node))?;
    let kind = if e.is_html_named(&local_name!("progress")) {
        ControlKind::Progress { done: progress(e) }
    } else {
        meter(e)
    };
    Some(Control {
        kind,
        text: String::new(),
        placeholder: false,
        options: Vec::new(),
        caret: None,
        focus: None,
        scroll: Point::default(),
        checked: false,
        disabled: false,
        content_fit: None,
    })
}

/// The number of an attribute; what follows the number does not count.
/// <https://html.spec.whatwg.org/multipage/common-microsyntaxes.html#rules-for-parsing-floating-point-number-values>
fn number(e: &ElementData, name: &str) -> Option<f64> {
    let text = e.attr(name)?.trim_ascii_start();
    let digits = |from: usize| {
        let rest = text.as_bytes().get(from..).unwrap_or_default();
        from + rest.iter().take_while(|b| b.is_ascii_digit()).count()
    };
    let at = |i: usize| text.as_bytes().get(i).copied();
    let mut end = digits(usize::from(matches!(at(0), Some(b'+' | b'-'))));
    if at(end) == Some(b'.') && digits(end + 1) > end + 1 {
        end = digits(end + 1);
    }
    if matches!(at(end), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(at(end + 1), Some(b'+' | b'-')));
        let exponent = end + 1 + sign;
        if digits(exponent) > exponent {
            end = digits(exponent);
        }
    }
    let value = text.get(..end)?.parse::<f64>().ok()?;
    value.is_finite().then_some(value)
}

/// <https://html.spec.whatwg.org/multipage/form-elements.html#the-progress-element>
fn progress(e: &ElementData) -> Option<f32> {
    let max = number(e, "max").filter(|&max| max > 0.0).unwrap_or(1.0);
    e.attr("value")?;
    let value = number(e, "value").unwrap_or(0.0).clamp(0.0, max);
    Some((value / max) as f32)
}

/// <https://html.spec.whatwg.org/multipage/form-elements.html#the-meter-element>
fn meter(e: &ElementData) -> ControlKind {
    let min = number(e, "min").unwrap_or(0.0);
    let max = number(e, "max").unwrap_or(1.0).max(min);
    let value = number(e, "value").unwrap_or(0.0).clamp(min, max);
    let low = number(e, "low").unwrap_or(min).clamp(min, max);
    let high = number(e, "high").unwrap_or(max).clamp(low, max);
    let optimum = number(e, "optimum")
        .unwrap_or(f64::midpoint(min, max))
        .clamp(min, max);
    // The regions in the order from the best one: beyond two borders is the worst.
    let level = if optimum < low {
        level(value <= low, value <= high)
    } else if optimum > high {
        level(value >= high, value >= low)
    } else {
        level((low..=high).contains(&value), true)
    };
    let filled = part(min, max, value) as f32;
    ControlKind::Meter { filled, level }
}

/// Where `value` is between `min` and `max`, from 0 to 1.
fn part(min: f64, max: f64, value: f64) -> f64 {
    let length = max - min;
    if length > 0.0 && length.is_finite() {
        ((value - min) / length).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn level(best: bool, next: bool) -> MeterLevel {
    match (best, next) {
        (true, _) => MeterLevel::Optimum,
        (false, true) => MeterLevel::Suboptimal,
        (false, false) => MeterLevel::Poor,
    }
}

/// The numbers of a slider.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Slider {
    min: f64,
    max: f64,
    step: Option<f64>,
    value: f64,
}

impl Slider {
    /// The slider `e` with the sanitized value `value`.
    pub(crate) fn of(e: &ElementData, value: &str) -> Slider {
        let (min, max) = range_bounds(e);
        Slider {
            min,
            max,
            step: range_step(e),
            value: value.parse::<f64>().unwrap_or(min),
        }
    }

    /// Where the value is, from 0 to 1.
    pub(crate) fn position(&self) -> f64 {
        part(self.min, self.max, self.value)
    }

    /// The value at `position` (from 0 to 1), before it is sanitized.
    pub(crate) fn value_at(&self, position: f64) -> String {
        format_range(self.min + (self.max - self.min) * position.clamp(0.0, 1.0))
    }

    /// The value that `key` gives, before it is sanitized; `None` for a key that does
    /// nothing here. The arrows go one step (a hundredth without steps), the page keys
    /// a tenth of the range.
    pub(crate) fn value_for(&self, key: &Key, rtl: bool) -> Option<String> {
        let length = self.max - self.min;
        let step = self.step.unwrap_or(length / 100.0);
        let page = (length / 10.0).max(step);
        let change = match key {
            Key::ArrowRight if rtl => -step,
            Key::ArrowLeft if rtl => step,
            Key::ArrowUp | Key::ArrowRight => step,
            Key::ArrowDown | Key::ArrowLeft => -step,
            Key::PageUp => page,
            Key::PageDown => -page,
            Key::Home => return Some(format_range(self.min)),
            Key::End => return Some(format_range(self.max)),
            _ => return None,
        };
        Some(format_range(
            (self.value + change).clamp(self.min, self.max),
        ))
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    fn kind(html: &str) -> ControlKind {
        let doc = swb_dom::parse_html(html);
        let mut nodes = doc.descendants(NodeId::DOCUMENT);
        let control = nodes.find_map(|node| control(&doc, node));
        control.expect("a bar").kind
    }

    #[test]
    fn the_part_of_a_progress_bar() {
        for (attributes, done) in [
            ("", None),
            ("value=.5", Some(0.5)),
            ("value=3 max=4", Some(0.75)),
            ("value=9 max=4", Some(1.0)),
            ("value=x", Some(0.0)),
            ("value=' .5e0px'", Some(0.5)),
            ("value=2.x max=4", Some(0.5)),
            ("value=.5 max=-1", Some(0.5)),
        ] {
            let kind = kind(&format!("<progress {attributes}>text</progress>"));
            assert_eq!(kind, ControlKind::Progress { done }, "{attributes}");
        }
    }

    #[test]
    fn the_regions_of_a_meter() {
        use MeterLevel::{Optimum, Poor, Suboptimal};
        for (attributes, filled, level) in [
            ("value=.5", 0.5, Optimum),
            ("value=.25 low=.3 high=.8 optimum=.9", 0.25, Poor),
            ("value=.5 low=.3 high=.8 optimum=.9", 0.5, Suboptimal),
            ("value=.75 low=.3 high=.7 optimum=.9", 0.75, Optimum),
            ("value=.75 low=.3 high=.7 optimum=.1", 0.75, Poor),
            ("value=.75 low=.3 high=.7", 0.75, Suboptimal),
            ("value=5 min=5 max=5", 0.0, Optimum),
            ("value=1e308 min=-1e308 max=1e308", 0.0, Optimum),
        ] {
            let kind = kind(&format!("<meter {attributes}></meter>"));
            assert_eq!(kind, ControlKind::Meter { filled, level }, "{attributes}");
        }
    }
}
