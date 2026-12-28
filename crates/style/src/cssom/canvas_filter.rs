//! The `filter` of the Canvas 2D context (HTML "filters",
//! <https://html.spec.whatwg.org/multipage/canvas.html#filters>): a string
//! parsed as the CSS `filter` property and computed against the style of the
//! canvas element, with the font size of the context for `em` (measured in
//! Chromium 148: the size in `font`, 10 px at first, not the element's
//! `font-size`; `rem` is 16 px).

use swb_css::{parse_component_values, trim_whitespace};

use crate::ComputedStyle;
use crate::parse::ParserContext;
use crate::properties::compute::{ComputeContext, apply};
use crate::properties::{CssWideKeyword, PropertyDeclaration, has_references, parse_declaration};
use crate::values::{FilterFunction, LengthContext};

/// The functions of the string `text` as a `filter` value, computed against
/// `parent` (the style of the canvas element; its `color` is `currentcolor`).
/// `font_size` is the size in px of the context's `font` (`1em`). `None` if
/// the string is not a filter list (`none` gives an empty one).
pub fn parse_canvas_filter(
    text: &str,
    parent: &ComputedStyle,
    font_size: f32,
) -> Option<Vec<FilterFunction>> {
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
            font_size,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Option<Vec<FilterFunction>> {
        parse_canvas_filter(text, &ComputedStyle::initial(), 10.0)
    }

    #[test]
    fn none_is_an_empty_list_and_a_chain_keeps_its_order() {
        assert_eq!(parse("none"), Some(Vec::new()));
        assert_eq!(
            parse("blur(2px) invert(50%)"),
            Some(vec![FilterFunction::Blur(2.0), FilterFunction::Invert(0.5)])
        );
    }

    #[test]
    fn em_is_the_font_size_of_the_context_and_rem_is_16_px() {
        assert_eq!(parse("blur(1em)"), Some(vec![FilterFunction::Blur(10.0)]));
        assert_eq!(parse("blur(1rem)"), Some(vec![FilterFunction::Blur(16.0)]));
    }

    #[test]
    fn strings_that_are_no_filter_list_give_none() {
        for text in [
            "",
            " ",
            "foo",
            "blur(2)",
            "blur(-1px)",
            "inherit",
            "initial",
            "unset",
            "none none",
            "blur(var(--x))",
            "blur(2px) foo",
        ] {
            assert_eq!(parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn references_and_calc_are_filters() {
        assert!(matches!(parse("url(#a) blur(1px)"), Some(v) if v.len() == 2));
        assert_eq!(
            parse("blur(calc(1px + 2px))"),
            Some(vec![FilterFunction::Blur(3.0)])
        );
    }
}
