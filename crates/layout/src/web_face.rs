//! The `@font-face` rules of a document as the face set of the text crate
//! (ADR 0022).

use swb_style::{FontFace, FontFaceSource, FontFaceStyle};
use swb_text::{Feature, WebFontFace, WebFontStyle};

/// The prefix of a `local()` source in the face set. A resolved URL always
/// has a scheme, so it never starts with this.
const LOCAL_PREFIX: &str = "local(";

/// The name of an installed font, if the source `source` of a face
/// ([`web_font_face`]) is `local()`: a full name or a PostScript name.
pub fn local_font_name(source: &str) -> Option<&str> {
    let name = source.strip_prefix(LOCAL_PREFIX)?;
    Some(name.strip_suffix(')').unwrap_or(name))
}

/// A face of an `@font-face` rule for the text crate. URL sources are
/// absolute URL strings; `local()` sources are `local(name)`.
pub fn web_font_face(face: &FontFace) -> WebFontFace {
    WebFontFace {
        family: face.family.to_string(),
        weight: face.weight,
        stretch: face.stretch,
        style: match face.style {
            FontFaceStyle::Auto => WebFontStyle::Auto,
            FontFaceStyle::Normal => WebFontStyle::Normal,
            FontFaceStyle::Italic => WebFontStyle::Italic,
            FontFaceStyle::Oblique(min, max) => WebFontStyle::Oblique(min, max),
        },
        unicode_range: face.unicode_range.clone(),
        size_adjust: face.size_adjust,
        ascent_override: face.ascent_override,
        descent_override: face.descent_override,
        line_gap_override: face.line_gap_override,
        variations: face.variation_settings.to_vec(),
        features: face
            .feature_settings
            .iter()
            .map(|&(tag, value)| Feature::from_setting(tag, value))
            .collect(),
        sources: face
            .sources
            .iter()
            .map(|source| match source {
                FontFaceSource::Url(url) => url.to_string(),
                FontFaceSource::Local(name) => format!("{LOCAL_PREFIX}{name})"),
            })
            .collect(),
    }
}
