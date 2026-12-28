//! The shadow and `filter` members of the 2D context (HTML "shadows" and
//! "filters", <https://html.spec.whatwg.org/multipage/canvas.html#shadows>,
//! <https://html.spec.whatwg.org/multipage/canvas.html#filters>; ADR 0071
//! section 5). The drawing is in `swb_canvas` (`layer.rs`); this file
//! converts the values of the setters.

use swb_js::Runtime;

use super::{data_of, with_canvas};
use crate::bindings::{self as b, Platform};
use crate::state::engine_mut;

/// The getter of `shadowColor`: the color as `fillStyle` writes it.
pub(super) fn shadow_color(rt: &mut Runtime, this: Platform) -> b::Result<String> {
    let shadow = with_canvas(rt, this, |c| c.state().shadow.clone())?;
    let [r, g, b, a] = shadow.color;
    Ok(shadow.text.as_deref().map_or_else(
        || swb_style::canvas_color_text(swb_style::Rgba::new(r, g, b, a)),
        str::to_owned,
    ))
}

/// The setter of `shadowColor`: a string that is no color is ignored;
/// `currentcolor` is the canvas element's color now.
pub(super) fn set_shadow_color(rt: &mut Runtime, this: Platform, value: &str) -> b::Result<()> {
    let Some(color) = swb_style::parse_canvas_color(value) else {
        return Ok(());
    };
    let element = data_of(rt, this)?.element;
    let fill = super::styles::fill_of(rt, element, color)?;
    with_canvas(rt, this, |c| {
        let shadow = &mut c.state_mut().shadow;
        shadow.color = fill.color;
        shadow.text = fill.text;
    })
}

/// The setter of `filter`: a value that is no filter list is ignored.
pub(super) fn set_filter(rt: &mut Runtime, this: Platform, value: &str) -> b::Result<()> {
    let element = data_of(rt, this)?.element;
    let font_size = with_canvas(rt, this, |c| c.state().text.font.size)?;
    if let Some(filter) = engine_mut(rt)?.canvas_filter(value, Some(element), font_size) {
        with_canvas(rt, this, |c| c.state_mut().filter = filter)?;
    }
    Ok(())
}
