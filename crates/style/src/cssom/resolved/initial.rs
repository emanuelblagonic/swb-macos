//! The resolved values of the properties that swb does not support, for
//! `getComputedStyle` only.
//!
//! Scripts read them without a check (the animation library of miro.com
//! calls `getComputedStyle(e).writingMode.endsWith("rl")`, and with
//! `undefined` the page stays invisible). swb lays out and paints as if each
//! property had its initial value, so that value is the true answer. A
//! `style` attribute, `CSS.supports()` and `@supports` still say that swb
//! does not know the property: a page that asks takes its other path.
//!
//! The values are Chromium 148's for a `div` without styles in a document
//! with the text color `rgb(1, 2, 3)` (`tools/probes/computed-initial.json`).
//! The table leaves out the new properties that pages detect in a computed
//! style (anchor positioning, scroll and view timelines, view transitions,
//! `corner-*-shape`, `text-box-*`), and the SVG properties that swb reads
//! from the elements when it draws them (`stop-color`, `marker-*`, `cx`).
//! A property that swb learns leaves the table (the unit test checks it).

/// Name and value, sorted by name. `currentcolor` stands for the element's
/// color.
static INITIAL: &[(&str, &str)] = &[
    ("-webkit-border-image", "none"),
    ("-webkit-box-align", "stretch"),
    ("-webkit-box-decoration-break", "slice"),
    ("-webkit-box-direction", "normal"),
    ("-webkit-box-flex", "0"),
    ("-webkit-box-ordinal-group", "1"),
    ("-webkit-box-pack", "start"),
    ("-webkit-box-reflect", "none"),
    ("-webkit-hyphenate-character", "auto"),
    ("-webkit-line-break", "auto"),
    ("-webkit-mask-box-image", "none"),
    ("-webkit-mask-box-image-outset", "0"),
    ("-webkit-mask-box-image-repeat", "stretch"),
    ("-webkit-mask-box-image-slice", "0 fill"),
    ("-webkit-mask-box-image-source", "none"),
    ("-webkit-mask-box-image-width", "auto"),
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
    ("-webkit-text-security", "none"),
    ("-webkit-user-drag", "auto"),
    ("-webkit-writing-mode", "horizontal-tb"),
    ("accent-color", "auto"),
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
    ("initial-letter", "normal"),
    ("math-depth", "0"),
    ("math-shift", "normal"),
    ("math-style", "normal"),
    ("offset-anchor", "auto"),
    ("offset-distance", "0px"),
    ("offset-path", "none"),
    ("offset-position", "normal"),
    ("offset-rotate", "auto 0deg"),
    ("orphans", "2"),
    ("overflow-clip-margin", "0px"),
    ("page", "auto"),
    ("print-color-adjust", "economy"),
    ("quotes", "auto"),
    ("ruby-align", "space-around"),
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
    ("text-combine-upright", "none"),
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
/// `color` (serialized) and the style `style`, if the property is one that
/// swb does not support: the value that the cascade chose when it is one
/// keyword ([`crate::set_keywords`]), else the initial value.
pub(super) fn value(property: &str, style: &crate::ComputedStyle, color: &str) -> Option<String> {
    let index = INITIAL.binary_search_by_key(&property, |row| row.0).ok()?;
    if let Some(set) = crate::set_keywords::resolved(property, style, color) {
        return Some(set);
    }
    Some(INITIAL[index].1.replace("currentcolor", color))
}

/// True if `property` (lower case) has a value here.
pub(crate) fn knows(property: &str) -> bool {
    INITIAL.binary_search_by_key(&property, |row| row.0).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_sorted_and_has_no_supported_property() {
        assert!(INITIAL.is_sorted_by(|a, b| a.0 < b.0));
        for (name, _) in INITIAL {
            assert!(super::super::canonical_name(name).is_none(), "{name}");
            assert!(
                crate::cssom::property_of_attribute(name).is_none(),
                "{name}"
            );
        }
    }

    #[test]
    fn values() {
        let initial = crate::ComputedStyle::initial();
        let value = |name| value(name, &initial, "rgb(1, 2, 3)");
        assert_eq!(value("writing-mode").as_deref(), Some("horizontal-tb"));
        assert_eq!(
            value("text-emphasis-color").as_deref(),
            Some("rgb(1, 2, 3)")
        );
        assert_eq!(value("text-emphasis").as_deref(), Some("none rgb(1, 2, 3)"));
        assert_eq!(value("anchor-name"), None);
        assert_eq!(value("no-such-property"), None);
    }
}
