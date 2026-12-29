//! The fonts that scripts reach (ADR 0051 section 13): the text of a
//! canvas, which shapes with the page's font context and starts the web
//! faces that it needs, and `document.fonts` (CSS Font Loading): the faces
//! of the document's `@font-face` rules with their loading state, the faces
//! that `load()` and `check()` find, and the start of a load.
//!
//! The page's font context is lent to a script task
//! ([`DocumentState::with_lent_fonts`]). A call first brings the face set
//! of the context up to date with the document's rules (a script can run
//! before the first layout), and after it starts the loads that it
//! requested, as a layout does.

use swb_canvas::FontSpec;
use swb_style::{FontFace, FontFaceStyle, font_display_name, unicode_range_text};
use swb_text::{FontContext, WebFaceId};
use swb_web::{FontFaceInfo, FontFaceStatus};

use super::DocumentState;

impl DocumentState {
    /// Brings the face set of the font context up to date with the
    /// document's `@font-face` rules: the DOM changes are processed and the
    /// stylist built if a sheet changed. Nothing before the style sheets
    /// have settled (no faces are known then).
    pub(super) fn prepare_web_faces(&mut self, fonts: &mut FontContext) {
        self.process_changes();
        if !self.stylesheets_settled() {
            return;
        }
        let env = self.media_environment();
        self.ensure_stylist(&env);
        self.update_web_font_faces(fonts);
    }

    /// Runs `f` with the font context for the text of a canvas (see
    /// [`swb_web::EngineHost::with_canvas_fonts`]).
    pub(crate) fn canvas_fonts(&mut self, f: &mut dyn FnMut(&mut FontContext)) -> bool {
        self.with_lent_fonts(|doc, fonts| {
            doc.prepare_web_faces(fonts);
            f(fonts);
            doc.start_font_loads(fonts);
        })
        .is_some()
    }

    /// The facts of the one face `id` (the number of a [`FontFaceInfo`]),
    /// without those of the others; `None` for a face that is gone.
    pub(crate) fn font_face_info(&mut self, id: u32) -> Option<FontFaceInfo> {
        self.with_lent_fonts(|doc, fonts| {
            doc.prepare_web_faces(fonts);
            let env = doc.media_environment();
            let stylist = doc.stylist.as_ref()?;
            let ids = fonts.rule_face_ids();
            let index = ids.iter().position(|face| face.raw() == id)?;
            let rule = stylist.font_faces(&env).into_iter().nth(index)?;
            Some(face_info(*ids.get(index)?, rule, fonts))
        })
        .flatten()
    }

    /// The number of the faces of `document.fonts` that rules have.
    pub(crate) fn font_face_count(&mut self) -> usize {
        self.with_lent_fonts(|doc, fonts| {
            doc.prepare_web_faces(fonts);
            fonts.rule_face_ids().len()
        })
        .unwrap_or(0)
    }

    /// The numbers of those faces, in rule order.
    pub(crate) fn font_face_ids(&mut self) -> Vec<u32> {
        self.with_lent_fonts(|doc, fonts| {
            doc.prepare_web_faces(fonts);
            fonts
                .rule_face_ids()
                .into_iter()
                .map(WebFaceId::raw)
                .collect()
        })
        .unwrap_or_default()
    }

    /// The numbers of the faces that `font` and `text` find.
    pub(crate) fn font_faces_for(&mut self, font: &FontSpec, text: &str) -> Vec<u32> {
        self.with_lent_fonts(|doc, fonts| {
            doc.prepare_web_faces(fonts);
            font.with_query(|query| fonts.web_faces_for(query, text))
                .into_iter()
                .map(WebFaceId::raw)
                .collect()
        })
        .unwrap_or_default()
    }

    /// Starts the faces among `ids` that no text needed yet.
    pub(crate) fn font_faces_load(&mut self, ids: &[u32]) {
        self.with_lent_fonts(|doc, fonts| {
            doc.prepare_web_faces(fonts);
            let faces: Vec<WebFaceId> =
                ids.iter().filter_map(|&id| fonts.web_face_id(id)).collect();
            fonts.request_web_faces(&faces);
            doc.start_font_loads(fonts);
        });
    }

    /// The state of each face of `ids`.
    pub(crate) fn font_face_statuses(&mut self, ids: &[u32]) -> Vec<Option<FontFaceStatus>> {
        self.with_lent_fonts(|_, fonts| fonts.web_face_statuses(ids))
            .unwrap_or_else(|| ids.iter().map(|_| None).collect())
    }
}

/// A face as `FontFace` reports it (Chromium's forms, measured for the
/// descriptors that the probes cover: `normal` for `auto`).
fn face_info(id: WebFaceId, rule: &FontFace, fonts: &FontContext) -> FontFaceInfo {
    let number = |v: f32| {
        if v.fract() == 0.0 && v.abs() < 1e9 {
            format!("{}", v as i64)
        } else {
            format!("{v}")
        }
    };
    let range = |range: Option<(f32, f32)>, unit: &str| match range {
        None => "normal".to_owned(),
        Some((a, b)) if a == b => format!("{}{unit}", number(a)),
        Some((a, b)) => format!("{}{unit} {}{unit}", number(a), number(b)),
    };
    let style = match rule.style {
        FontFaceStyle::Auto | FontFaceStyle::Normal => "normal".to_owned(),
        FontFaceStyle::Italic => "italic".to_owned(),
        FontFaceStyle::Oblique(a, b) if a == b => format!("oblique {}deg", number(a)),
        FontFaceStyle::Oblique(a, b) => format!("oblique {}deg {}deg", number(a), number(b)),
    };
    let features: Vec<String> = rule
        .feature_settings
        .iter()
        .map(|&(tag, value)| {
            format!(
                "\"{}\" {value}",
                String::from_utf8_lossy(&tag).trim_end_matches('\0')
            )
        })
        .collect();
    let variations: Vec<String> = rule
        .variation_settings
        .iter()
        .map(|&(tag, value)| format!("\"{}\" {value}", String::from_utf8_lossy(&tag)))
        .collect();
    // The ratio of a percentage has its rounding error.
    let percent = |ratio: f32| format!("{}%", number((ratio * 1e6).round() / 1e4));
    FontFaceInfo {
        id: id.raw(),
        family: rule.family.to_string(),
        style,
        weight: range(rule.weight, ""),
        stretch: range(rule.stretch, "%"),
        unicode_range: unicode_range_text(&rule.unicode_range),
        feature_settings: if features.is_empty() {
            "normal".to_owned()
        } else {
            features.join(", ")
        },
        display: font_display_name(rule.display),
        overrides: [
            rule.ascent_override,
            rule.descent_override,
            rule.line_gap_override,
        ]
        .map(|ratio| ratio.map_or("normal".to_owned(), percent)),
        size_adjust: percent(rule.size_adjust),
        variation_settings: if variations.is_empty() {
            "normal".to_owned()
        } else {
            variations.join(", ")
        },
        status: fonts.web_face_status(id).unwrap_or(FontFaceStatus::Error),
    }
}
