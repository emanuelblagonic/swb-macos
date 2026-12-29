//! `@font-face` descriptors that a script gives: the constructor and the
//! attributes of `FontFace` (CSS Font Loading Module Level 3,
//! <https://drafts.csswg.org/css-font-loading/#fontface-interface>; ADR 0051 section 13).
//!
//! A value goes through the parser of the descriptor in an `@font-face`
//! rule. The texts that a descriptor reads back follow Chromium 148
//! (`tools/probes/font-faces.json`, the cases `descriptors` and
//! `descriptor-rows`).

use std::fmt::Write as _;
use std::sync::Arc;

use swb_css::{
    ComponentValue, parse_descriptor_value, serialize_component_values, serialize_identifier,
    serialize_string, split_on_commas, trim_whitespace,
};
use url::Url;

use super::{FontDisplay, FontFace, GenericFamily, apply, parse_sources, parse_unicode_range};
use crate::parse::ParserContext;
use crate::properties::CssWideKeyword;

impl FontFace {
    /// A face of a script: the family name `family` as it is, no sources
    /// and the initial value of every descriptor.
    pub fn of_script(family: &str) -> FontFace {
        FontFace {
            family: Arc::from(family),
            ..FontFace::initial()
        }
    }

    /// Sets the sources from the text of a `src` descriptor, with relative
    /// URLs resolved against `base`. False if no source is usable.
    pub fn set_sources(&mut self, text: &str, base: Option<Url>) -> bool {
        let Some(values) = parse_descriptor_value("src", text) else {
            return false;
        };
        let cx = ParserContext::author(base.map(Arc::new), false);
        match parse_sources(&values, &cx) {
            Some(sources) => {
                self.sources = sources;
                true
            }
            None => false,
        }
    }

    /// Sets the descriptor `name` (`font-weight`, `unicode-range`, ...) from
    /// a text. Returns the text that the attribute of `FontFace` reads back,
    /// `None` (and no change) for a value that does not parse.
    pub fn set_descriptor(&mut self, name: &str, text: &str) -> Option<String> {
        let values = parse_descriptor_value(name, text)?;
        let values = trim_whitespace(&values);
        if values.is_empty() {
            return None;
        }
        match name {
            "unicode-range" => {
                self.unicode_range = parse_unicode_range(values)?;
                return Some(unicode_range_text(&self.unicode_range));
            }
            "font-variant" => return variant(values),
            _ => {}
        }
        if !apply(name, values, self) {
            return None;
        }
        Some(match name {
            "font-feature-settings" => settings_text(values, true),
            "font-variation-settings" => settings_text(values, false),
            _ => serialize_component_values(values).to_ascii_lowercase(),
        })
    }
}

/// The family name as the constructor of `FontFace` with a `src` text reads
/// it back (measured): an identifier that a rule could have is itself, any
/// other name a CSS string.
pub fn family_name_text(family: &str) -> String {
    let mut ident = String::new();
    serialize_identifier(family, &mut ident);
    let plain = !family.is_empty()
        && ident == family
        && GenericFamily::from_ident(family).is_none()
        && CssWideKeyword::from_ident(family).is_none()
        && !family.eq_ignore_ascii_case("default");
    if plain {
        return ident;
    }
    let mut text = String::new();
    serialize_string(family, &mut text);
    text
}

/// `unicode-range` as `FontFace.unicodeRange` gives it.
pub fn unicode_range_text(ranges: &[(u32, u32)]) -> String {
    let mut text = String::new();
    for &(start, end) in ranges {
        if !text.is_empty() {
            text.push_str(", ");
        }
        let _ = write!(text, "U+{start:X}");
        if start != end {
            let _ = write!(text, "-{end:X}");
        }
    }
    text
}

/// The name of a `font-display` value.
pub fn font_display_name(display: FontDisplay) -> &'static str {
    match display {
        FontDisplay::Auto => "auto",
        FontDisplay::Block => "block",
        FontDisplay::Swap => "swap",
        FontDisplay::Fallback => "fallback",
        FontDisplay::Optional => "optional",
    }
}

/// The text of a feature or variation list as `FontFace` reads it back
/// (measured in Chromium 148): the settings in the order and the number of
/// the page, `on` and a value of 1 left out, `off` as 0, numbers as numbers.
/// `values` parsed already.
fn settings_text(values: &[ComponentValue], feature: bool) -> String {
    if values.iter().any(|v| v.is_ident("normal")) {
        return "normal".to_owned();
    }
    let items: Vec<String> = split_on_commas(values)
        .map(|item| {
            let mut words = item.iter().filter(|v| !v.is_whitespace());
            let tag = match words.next() {
                Some(ComponentValue::String(tag)) => format!("\"{tag}\""),
                _ => String::new(),
            };
            let value = match words.next() {
                Some(v) if v.is_ident("on") => String::new(),
                Some(v) if v.is_ident("off") => " 0".to_owned(),
                Some(ComponentValue::Number(n)) => {
                    let value = if n.value == 0.0 { 0.0 } else { n.value };
                    if feature && value == 1.0 {
                        String::new()
                    } else {
                        format!(" {value}")
                    }
                }
                _ if feature => String::new(),
                _ => " 1".to_owned(),
            };
            format!("{tag}{value}")
        })
        .collect();
    items.join(", ")
}

/// `font-variant` of a descriptor: Chromium takes `normal` and `small-caps`
/// only (measured).
fn variant(values: &[ComponentValue]) -> Option<String> {
    let mut words = values.iter().filter(|v| !v.is_whitespace());
    let word = words.next()?.as_ident()?.to_ascii_lowercase();
    (words.next().is_none() && matches!(word.as_str(), "normal" | "small-caps")).then_some(word)
}

#[cfg(test)]
mod tests {
    use super::super::FontFaceStyle;
    use super::*;

    /// The text of descriptor `name` after `text` was set on a new face.
    fn set(name: &str, text: &str) -> Option<String> {
        FontFace::of_script("A").set_descriptor(name, text)
    }

    /// Measured in Chromium 148 (probe case `descriptor-rows`: the same rows as
    /// attribute writes of `new FontFace('A', 'url(f.woff2)')`).
    #[test]
    fn descriptors_read_back() {
        for (name, text, expected) in [
            ("font-style", "ITALIC", "italic"),
            ("font-style", "oblique 20deg 10deg", "oblique 20deg 10deg"),
            ("font-weight", "bold", "bold"),
            ("font-weight", "400.5", "400.5"),
            ("font-weight", "900 100", "900 100"),
            ("font-stretch", "condensed", "condensed"),
            ("font-stretch", "50% 200%", "50% 200%"),
            ("unicode-range", "U+0025-00FF, u+4??", "U+25-FF, U+400-4FF"),
            ("unicode-range", "U+26", "U+26"),
            ("font-feature-settings", "\"liga\"", "\"liga\""),
            ("font-variation-settings", "\"wght\" 400", "\"wght\" 400"),
            ("font-display", "SWAP", "swap"),
            ("ascent-override", "90%", "90%"),
            ("size-adjust", "90%", "90%"),
            ("font-variant", "small-caps", "small-caps"),
        ] {
            assert_eq!(set(name, text).as_deref(), Some(expected), "{name}: {text}");
        }
        for (name, text) in [
            ("font-style", "foo"),
            ("font-weight", "lighter"),
            ("font-weight", ""),
            ("font-stretch", "9"),
            ("unicode-range", "zz"),
            ("font-feature-settings", "q"),
            ("font-display", "zz"),
            ("ascent-override", "x"),
            ("font-variant", "zz"),
            ("font-variant", "none small-caps"),
            ("size-adjust", "-1%"),
            ("font-weight", "400; color: red"),
        ] {
            assert_eq!(set(name, text), None, "{name}: {text}");
        }
    }

    /// Settings read back in the order and with the duplicates of the page, as
    /// Chromium 148 does (the parsed list is sorted and has one value per tag).
    #[test]
    fn settings_read_back_as_written() {
        for (name, text, expected) in [
            (
                "font-feature-settings",
                "\"liga\" 2, \"kern\"",
                "\"liga\" 2, \"kern\"",
            ),
            (
                "font-feature-settings",
                "\"liga\", \"liga\" 0",
                "\"liga\", \"liga\" 0",
            ),
            (
                "font-feature-settings",
                "\"liga\" off, \"ss01\" ON",
                "\"liga\" 0, \"ss01\"",
            ),
            (
                "font-variation-settings",
                "\"wght\" 400, \"wdth\" 50",
                "\"wght\" 400, \"wdth\" 50",
            ),
            (
                "font-variation-settings",
                "\"wght\" 1e-2, \"opsz\" -0",
                "\"wght\" 0.01, \"opsz\" 0",
            ),
            ("font-variant", "SMALL-CAPS", "small-caps"),
        ] {
            assert_eq!(set(name, text).as_deref(), Some(expected), "{name}: {text}");
        }
        // Chromium takes `normal` and `small-caps` only.
        for text in ["none", "all-small-caps", "small-caps normal", "ruby"] {
            assert_eq!(set("font-variant", text), None, "{text}");
        }
    }

    #[test]
    fn a_descriptor_changes_the_face() {
        let mut face = FontFace::of_script("A b");
        assert_eq!(&*face.family, "A b");
        assert!(face.set_descriptor("font-weight", "900 100").is_some());
        assert_eq!(face.weight, Some((100.0, 900.0)));
        assert!(face.set_descriptor("font-weight", "x").is_none());
        assert_eq!(face.weight, Some((100.0, 900.0)));
        assert!(face.set_descriptor("font-style", "italic").is_some());
        assert_eq!(face.style, FontFaceStyle::Italic);
    }

    #[test]
    fn sources_of_scripts() {
        let base = Url::parse("https://example.com/a/b.html").ok();
        let sources = |text: &str| {
            let mut face = FontFace::of_script("A");
            let valid = face.set_sources(text, base.clone());
            (valid, face.sources.len())
        };
        assert_eq!(
            sources("url(f.woff2) format('woff2'), url(x.ttf)"),
            (true, 2)
        );
        assert_eq!(sources("local(Arial)"), (true, 1));
        assert_eq!(sources("url("), (false, 0));
        for bad in [
            "f.woff2",
            "",
            "url(a) format(\"foo\")",
            "url(f.woff2);",
            "none",
        ] {
            assert_eq!(sources(bad), (false, 0), "{bad}");
        }
    }

    /// Measured in Chromium 148 (probe case `descriptor-rows`).
    #[test]
    fn family_names_read_back() {
        for (name, text) in [
            ("A", "A"),
            ("My Font", "\"My Font\""),
            ("\"My Font\"", "\"\\\"My Font\\\"\""),
            ("1 a", "\"1 a\""),
            ("", "\"\""),
            ("serif", "\"serif\""),
            ("inherit", "\"inherit\""),
            ("a!", "\"a!\""),
        ] {
            assert_eq!(family_name_text(name), text);
        }
    }
}
