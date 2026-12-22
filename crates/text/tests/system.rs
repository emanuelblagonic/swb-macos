//! Tests with the system fonts (fontconfig, Core Text on macOS). They depend on the installed
//! fonts, so they check only properties that hold on any machine, and skip
//! when there are no fonts.

use swb_text::{FamilyName, FontContext, FontQuery, GenericFamily, ShapeOptions};

use FamilyName::{Generic, Named};

/// The system context, or `None` (with a message) if it has no fonts.
fn system() -> Option<FontContext> {
    let mut ctx = FontContext::system();
    let families = [Generic(GenericFamily::SansSerif)];
    let font = ctx.select(&FontQuery::new(&families));
    if ctx.font_info(font).is_none() {
        eprintln!("skipping: no system fonts");
        return None;
    }
    Some(ctx)
}

#[test]
fn selects_sans_serif() {
    let Some(mut ctx) = system() else { return };
    let families = [Generic(GenericFamily::SansSerif)];
    let query = FontQuery::new(&families);
    let font = ctx.select(&query);
    let info = ctx.font_info(font).unwrap();
    assert!(info.path.exists(), "{}", info.path.display());
    let metrics = ctx.metrics(font, 16.0);
    assert!(metrics.ascent > 0.0 && metrics.descent > 0.0);
    let run = ctx.shape(font, 16.0, "Hello", &ShapeOptions::default());
    assert_eq!(run.glyphs.len(), 5);
    assert!(run.advance > 0.0);
    assert_eq!(ctx.itemize("Hello world", &query).len(), 1);
}

#[test]
fn every_generic_family_resolves() {
    let Some(mut ctx) = system() else { return };
    for generic in GenericFamily::ALL {
        let families = [Generic(generic)];
        let font = ctx.select(&FontQuery::new(&families));
        assert!(ctx.font_info(font).is_some(), "{generic:?}");
    }
}

#[test]
fn missing_family_falls_through_to_next() {
    let Some(mut ctx) = system() else { return };
    let with_missing = [
        Named("No Such Font Family 7f3a"),
        Generic(GenericFamily::Monospace),
    ];
    let monospace = [Generic(GenericFamily::Monospace)];
    assert_eq!(
        ctx.select(&FontQuery::new(&with_missing)),
        ctx.select(&FontQuery::new(&monospace))
    );
}

#[test]
fn itemize_covers_mixed_text() {
    let Some(mut ctx) = system() else { return };
    let families = [Generic(GenericFamily::Serif)];
    let query = FontQuery::new(&families);
    let text = "Latin Кирилица Ελληνικά ☃ 中文 ไทย";
    let runs = ctx.itemize(text, &query);
    assert_eq!(runs.first().unwrap().range.start, 0);
    assert_eq!(runs.last().unwrap().range.end, text.len());
    for pair in runs.windows(2) {
        assert_eq!(pair[0].range.end, pair[1].range.start);
    }
}

/// The values of Chrome on macOS at 100 px (ascent, descent).
#[cfg(target_os = "macos")]
#[test]
fn line_metrics_are_those_of_chrome() {
    let mut ctx = FontContext::system();
    for (family, expected) in [
        ("Times", (90.0, 25.0)),
        ("Helvetica", (92.0, 23.0)),
        ("Helvetica-Light", (92.0, 23.0)),
        ("Courier", (90.0, 25.0)),
        // Chrome's line box has 91 + 24: half of the line gap of 4 px is on
        // each side.
        ("Times New Roman", (89.0, 22.0)),
        ("Menlo", (93.0, 24.0)),
    ] {
        let font = ctx.select(&FontQuery::new(&[Named(family)]));
        let metrics = ctx.metrics(font, 100.0);
        assert_eq!(
            (metrics.line_ascent(), metrics.line_descent()),
            expected,
            "{family}"
        );
    }
}

/// The width of 100 times `n` in Chrome on macOS 26, by font size. Another
/// version of the system font can differ a little.
#[cfg(target_os = "macos")]
#[test]
fn system_font_changes_with_the_size_as_in_chrome() {
    use swb_text::FontStyle;
    let mut ctx = FontContext::system();
    let families = [Generic(GenericFamily::SystemUi)];
    for (weight, style, size, expected) in [
        (400.0, FontStyle::Normal, 6.0, 374.125),
        (400.0, FontStyle::Normal, 12.0, 700.203),
        (400.0, FontStyle::Normal, 17.0, 948.781),
        (400.0, FontStyle::Normal, 20.0, 1095.703),
        (400.0, FontStyle::Normal, 40.0, 2144.531),
        (700.0, FontStyle::Normal, 12.0, 752.938),
        (400.0, FontStyle::Italic, 12.0, 701.953),
        (400.0, FontStyle::Italic, 40.0, 2173.828),
    ] {
        let mut query = FontQuery::new(&families);
        query.weight = weight;
        query.style = style;
        query.size = Some(size);
        let font = ctx.select(&query);
        let run = ctx.shape(font, size, &"n".repeat(100), &ShapeOptions::default());
        assert!(
            (run.advance / expected - 1.0).abs() < 0.005,
            "{weight} {style:?} {size}: {} instead of {expected}",
            run.advance
        );
    }
}
