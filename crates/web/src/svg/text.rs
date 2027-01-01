//! The places of the characters of an SVG text for scripts (`SVGTextContentElement`,
//! SVG 2 §11.11,
//! <https://svgwg.org/svg2-draft/text.html#InterfaceSVGTextContentElement>). The
//! engine answers from its layout.
//!
//! Measured in Chrome 159: a character is a UTF-16 unit that is drawn (collapsed
//! white space is none); an index outside of the text throws; a text that is not
//! drawn has no characters. Departure: Chrome also answers for a text in `defs`.

use swb_dom::NodeId;
use swb_js::{Gc, Object};

use super::geometry::{new_point, new_rect};
use crate::SvgChar;
use crate::bindings::{self as b, Cx, Exception};
use crate::generated as g;
use crate::generated::types::DOMPointInit;
use crate::state::{WebState, engine_laid_out};

/// The character `index`; `IndexSizeError` if the text has no such one.
fn character(cx: &mut Cx<'_>, this: NodeId, index: u32) -> b::Result<SvgChar> {
    let engine = engine_laid_out(cx.rt)?;
    let found = engine.svg_char(this, index as usize);
    cx.rt.check_time()?;
    found.ok_or_else(|| bad_index(index))
}

fn bad_index(index: u32) -> Exception {
    Exception::dom(
        "IndexSizeError",
        format!("The character index {index} is not in the text."),
    )
}

impl g::svg_text_content_element::SVGTextContentElementImpl for WebState {
    fn get_number_of_chars(cx: &mut Cx<'_>, this: NodeId) -> b::Result<i32> {
        let count = engine_laid_out(cx.rt)?.svg_text_count(this);
        cx.rt.check_time()?;
        Ok(i32::try_from(count).unwrap_or(i32::MAX))
    }

    fn get_computed_text_length(cx: &mut Cx<'_>, this: NodeId) -> b::Result<f32> {
        let length = engine_laid_out(cx.rt)?.svg_text_length(this, None);
        cx.rt.check_time()?;
        Ok(length)
    }

    fn get_sub_string_length(
        cx: &mut Cx<'_>,
        this: NodeId,
        charnum: u32,
        nchars: u32,
    ) -> b::Result<f32> {
        character(cx, this, charnum)?;
        let part = (charnum as usize, nchars as usize);
        Ok(engine_laid_out(cx.rt)?.svg_text_length(this, Some(part)))
    }

    fn get_start_position_of_char(
        cx: &mut Cx<'_>,
        this: NodeId,
        charnum: u32,
    ) -> b::Result<Gc<Object>> {
        let point = character(cx, this, charnum)?.start;
        new_point(cx, point)
    }

    fn get_end_position_of_char(
        cx: &mut Cx<'_>,
        this: NodeId,
        charnum: u32,
    ) -> b::Result<Gc<Object>> {
        let point = character(cx, this, charnum)?.end;
        new_point(cx, point)
    }

    fn get_extent_of_char(cx: &mut Cx<'_>, this: NodeId, charnum: u32) -> b::Result<Gc<Object>> {
        let extent = character(cx, this, charnum)?.extent;
        new_rect(cx, extent)
    }

    fn get_rotation_of_char(cx: &mut Cx<'_>, this: NodeId, charnum: u32) -> b::Result<f32> {
        Ok(character(cx, this, charnum)?.angle)
    }

    fn get_char_num_at_position(
        cx: &mut Cx<'_>,
        this: NodeId,
        point: DOMPointInit,
    ) -> b::Result<i32> {
        // `as` saturates.
        let point = (point.x as f32, point.y as f32);
        let found = engine_laid_out(cx.rt)?.svg_char_at(this, point);
        cx.rt.check_time()?;
        Ok(found.and_then(|i| i32::try_from(i).ok()).unwrap_or(-1))
    }
}
