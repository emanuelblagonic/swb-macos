//! The `filter` of the Canvas 2D context (HTML "filters",
//! <https://html.spec.whatwg.org/multipage/canvas.html#filters>): a string
//! parsed as the CSS `filter` property and computed against the style of the
//! canvas element.

use swb_css::{parse_component_values, trim_whitespace};

use crate::ComputedStyle;
use crate::parse::ParserContext;
use crate::properties::compute::{ComputeContext, apply};
use crate::properties::{CssWideKeyword, PropertyDeclaration, has_references, parse_declaration};
use crate::values::{FilterFunction, LengthContext};

/// The functions of the string `text` as a `filter` value, computed against
/// `parent` (the style of the canvas element). `None` if the string is not a
/// filter list (`none` gives an empty one).
pub fn parse_canvas_filter(text: &str, parent: &ComputedStyle) -> Option<Vec<FilterFunction>> {
    let values = parse_component_values(text);
    let values = trim_whitespace(&values);
    if values.is_empty() || CssWideKeyword::from_value(values).is_some() || has_references(values) {
        return None;
    }
    let mut declarations = Vec::new();
    let context = ParserContext::author(None, false);
    if !parse_declaration("filter", values, &context, &mut declarations) {
        return None;
    }
    let mut style = ComputedStyle::inherit_from(parent);
    let ccx = ComputeContext {
        parent,
        lengths: LengthContext {
            font_size: parent.font_size,
            root_font_size: 16.0,
            ..LengthContext::DEFAULT
        },
        element: None,
        quirks: false,
        scale: 1.0,
    };
    for declaration in &declarations {
        let PropertyDeclaration::Value(value) = declaration else {
            return None;
        };
        apply(value, &ccx, &mut style);
    }
    Some(style.filter.functions().to_vec())
}
