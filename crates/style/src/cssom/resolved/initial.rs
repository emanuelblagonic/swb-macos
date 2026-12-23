//! The resolved values of the properties that swb does not support, for
//! `getComputedStyle` only.
//!
//! Scripts read them without a check (measured: the animation library of
//! miro.com calls `getComputedStyle(e).writingMode.endsWith("rl")`, and
//! with `undefined` the page stays invisible). swb lays out and paints as if
//! each had its initial value, so that value is the true answer. A `style`
//! attribute, `CSS.supports()` and `@supports` still say that swb does not
//! know them: a page that asks takes its other path.
//!
//! The values are Chrome 159's for a `body` without styles. The table leaves
//! out new properties that pages detect in a computed style (anchor
//! positioning, scroll timelines, view transitions), and the SVG properties
//! that swb reads from the elements when it draws them (`stop-color`).

/// Name and value, sorted by name. `currentcolor` stands for the element's
/// color.
static INITIAL: &[(&str, &str)] = &[
    ("-webkit-backface-visibility", "visible"),
    ("-webkit-box-align", "stretch"),
    ("-webkit-box-decoration-break", "slice"),
    ("-webkit-box-direction", "normal"),
    ("-webkit-box-flex", "0"),
    ("-webkit-box-ordinal-group", "1"),
    ("-webkit-box-pack", "start"),
    ("-webkit-column-break-after", "auto"),
    ("-webkit-column-break-before", "auto"),
    ("-webkit-column-break-inside", "auto"),
    ("-webkit-column-rule", "3px currentcolor"),
    ("-webkit-column-rule-color", "currentcolor"),
    ("-webkit-column-rule-style", "none"),
    ("-webkit-column-rule-width", "3px"),
    ("-webkit-column-span", "none"),
    ("-webkit-hyphenate-character", "auto"),
    ("-webkit-line-break", "auto"),
    ("-webkit-print-color-adjust", "economy"),
    ("-webkit-ruby-position", "before"),
    ("-webkit-shape-image-threshold", "0"),
    ("-webkit-shape-margin", "0px"),
    ("-webkit-shape-outside", "none"),
    ("-webkit-text-combine", "none"),
    ("-webkit-text-emphasis", "none currentcolor"),
    ("-webkit-text-emphasis-color", "currentcolor"),
    ("-webkit-text-emphasis-position", "over"),
    ("-webkit-text-emphasis-style", "none"),
    ("-webkit-text-orientation", "vertical-right"),
    ("-webkit-transform-style", "flat"),
    ("-webkit-user-drag", "auto"),
    ("-webkit-writing-mode", "horizontal-tb"),
    ("backface-visibility", "visible"),
    ("background-blend-mode", "normal"),
    ("baseline-source", "auto"),
    ("box-decoration-break", "slice"),
    ("break-after", "auto"),
    ("break-before", "auto"),
    ("break-inside", "auto"),
    ("caret-animation", "auto"),
    ("caret-color", "currentcolor"),
    ("caret-shape", "auto"),
    ("column-fill", "balance"),
    ("column-rule", "3px currentcolor"),
    ("column-rule-color", "currentcolor"),
    ("column-rule-style", "none"),
    ("column-rule-width", "3px"),
    ("column-span", "none"),
    ("font-kerning", "auto"),
    ("font-language-override", "normal"),
    ("font-optical-sizing", "auto"),
    ("font-palette", "normal"),
    ("font-size-adjust", "none"),
    ("font-synthesis", "weight style small-caps"),
    ("font-synthesis-small-caps", "auto"),
    ("font-synthesis-style", "auto"),
    ("font-synthesis-weight", "auto"),
    ("font-variant-alternates", "normal"),
    ("font-variant-east-asian", "normal"),
    ("font-variant-emoji", "normal"),
    ("font-variant-position", "normal"),
    ("forced-color-adjust", "auto"),
    ("hyphenate-character", "auto"),
    ("hyphenate-limit-chars", "auto"),
    ("image-orientation", "from-image"),
    ("math-depth", "0"),
    ("math-shift", "normal"),
    ("math-style", "normal"),
    ("orphans", "2"),
    ("page", "auto"),
    ("page-break-after", "auto"),
    ("page-break-before", "auto"),
    ("page-break-inside", "auto"),
    ("print-color-adjust", "economy"),
    ("quotes", "auto"),
    ("ruby-align", "space-around"),
    ("ruby-overhang", "auto"),
    ("ruby-position", "over"),
    ("scroll-behavior", "auto"),
    ("scroll-snap-align", "none"),
    ("scroll-snap-stop", "normal"),
    ("scroll-snap-type", "none"),
    ("scrollbar-color", "auto"),
    ("scrollbar-gutter", "auto"),
    ("shape-image-threshold", "0"),
    ("shape-margin", "0px"),
    ("shape-outside", "none"),
    ("text-align-last", "auto"),
    ("text-autospace", "no-autospace"),
    ("text-decoration-inset", "0px"),
    ("text-emphasis", "none currentcolor"),
    ("text-emphasis-color", "currentcolor"),
    ("text-emphasis-position", "over"),
    ("text-emphasis-style", "none"),
    ("text-justify", "auto"),
    ("text-orientation", "mixed"),
    ("text-rendering", "auto"),
    ("text-spacing-trim", "normal"),
    ("transform-box", "view-box"),
    ("transform-style", "flat"),
    ("widows", "2"),
    ("writing-mode", "horizontal-tb"),
    ("zoom", "1"),
];

/// The value of `property` (lower case) for an element with the text color
/// `color` (serialized), if the property is one that swb does not support.
pub(super) fn value(property: &str, color: &str) -> Option<String> {
    let index = INITIAL.binary_search_by_key(&property, |row| row.0).ok()?;
    Some(INITIAL[index].1.replace("currentcolor", color))
}

/// True if `property` (lower case) has a value here.
pub(crate) fn knows(property: &str) -> bool {
    INITIAL.binary_search_by_key(&property, |row| row.0).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Also: a property that swb learns leaves this table.
    #[test]
    fn the_table_is_sorted_and_has_no_supported_property() {
        assert!(INITIAL.is_sorted_by(|a, b| a.0 < b.0));
        for (name, _) in INITIAL {
            assert!(super::super::canonical_name(name).is_none(), "{name}");
        }
    }

    #[test]
    fn values() {
        let value = |name| value(name, "rgb(1, 2, 3)");
        assert_eq!(value("writing-mode").as_deref(), Some("horizontal-tb"));
        assert_eq!(value("caret-color").as_deref(), Some("rgb(1, 2, 3)"));
        assert_eq!(value("column-rule").as_deref(), Some("3px rgb(1, 2, 3)"));
        assert_eq!(value("anchor-name"), None);
        assert_eq!(value("no-such-property"), None);
    }
}
