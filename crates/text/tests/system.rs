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

/// Chrome 159 makes an installed font bold above a weight of 500 if the font has no bold face,
/// and never a font that the system calls bold.
#[cfg(target_os = "macos")]
#[test]
fn installed_fonts_get_a_synthetic_bold_above_500() {
    let mut ctx = FontContext::system();
    let mut font = |family, weight| {
        let families = [Named(family)];
        let mut query = FontQuery::new(&families);
        query.weight = weight;
        ctx.select(&query)
    };
    assert_eq!(font("Monaco", 400.0), font("Monaco", 500.0));
    assert_ne!(font("Monaco", 500.0), font("Monaco", 501.0));
    assert_eq!(font("Monaco", 501.0), font("Monaco", 900.0));
    assert_eq!(font("Impact", 400.0), font("Impact", 900.0));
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

/// The width of a text in Chrome 159 on macOS 26 by `font-stretch`.
#[cfg(target_os = "macos")]
#[test]
fn font_stretch_is_the_width_axis_of_the_system_font() {
    let mut ctx = FontContext::system();
    let families = [Generic(GenericFamily::SystemUi)];
    for (weight, size, stretch, expected) in [
        (400.0, 16.0, 30.0, 101.55),
        (400.0, 16.0, 75.0, 172.81),
        (400.0, 16.0, 100.0, 198.5),
        (400.0, 16.0, 125.0, 240.25),
        (400.0, 16.0, 300.0, 281.94),
        (700.0, 16.0, 75.0, 187.22),
        (400.0, 40.0, 75.0, 404.69),
    ] {
        let mut query = FontQuery::new(&families);
        query.weight = weight;
        query.size = Some(size);
        query.stretch = stretch;
        let font = ctx.select(&query);
        let text = "Hamburgefonstiv 0123 AVA";
        let run = ctx.shape(font, size, text, &ShapeOptions::default());
        assert!(
            (run.advance / expected - 1.0).abs() < 0.005,
            "{weight} {size} {stretch}: {} instead of {expected}",
            run.advance
        );
    }
}

/// `ch` and `ex` of the system font in Chrome 159 on macOS 26.
#[cfg(target_os = "macos")]
#[test]
fn units_of_the_system_font_follow_the_size() {
    let mut ctx = FontContext::system();
    let families = [Generic(GenericFamily::SystemUi)];
    for (size, ch, ex) in [
        (12.0, 0.62988, 0.52637),
        (20.0, 0.62434, 0.52198),
        (28.0, 0.60645, 0.50781),
        (96.0, 0.60645, 0.50781),
    ] {
        let mut query = FontQuery::new(&families);
        query.size = Some(size);
        let ratios = ctx.unit_ratios(&query);
        assert!((ratios.ch - ch).abs() < 0.002, "{size}: {ratios:?}");
        assert!((ratios.ex - ex).abs() < 0.002, "{size}: {ratios:?}");
    }
}

/// Characters that the fonts of the page lack come from Times first, also for
/// a sans-serif font.
#[cfg(target_os = "macos")]
#[test]
fn times_comes_before_the_fallback_order() {
    let mut ctx = FontContext::system();
    for (family, c, expected) in [
        ("Georgia", "ἀ", "Times"),
        ("Verdana", "ἀ", "Times"),
        ("Georgia", "ƀ", "Times New Roman"),
        ("Verdana", "ƀ", "Helvetica"),
        ("Helvetica", "ἀ", "Helvetica"),
    ] {
        let families = [Named(family)];
        let runs = ctx.itemize(c, &FontQuery::new(&families));
        assert_eq!(runs.len(), 1);
        let info = ctx.font_info(runs[0].font).unwrap();
        assert_eq!(info.family, expected, "{c} after {family}");
    }
}

/// `-apple-system` is no family in Chrome on macOS. With the test fonts it is
/// the system font, as on the other systems.
#[cfg(target_os = "macos")]
#[test]
fn apple_system_is_no_family() {
    let families = [Named("-apple-system"), Named("Menlo")];
    let mut ctx = FontContext::system();
    let font = ctx.select(&FontQuery::new(&families));
    assert_eq!(ctx.font_info(font).unwrap().family, "Menlo");

    let families = [Named("-apple-system"), Named("Courier")];
    let mut ctx = FontContext::for_tests();
    let font = ctx.select(&FontQuery::new(&families));
    assert_eq!(ctx.font_info(font).unwrap().family, "Liberation Sans");
}
