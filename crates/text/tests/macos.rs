//! Emoji and symbols with the system fonts of macOS.
#![cfg(target_os = "macos")]

use swb_text::{FamilyName, FontContext, FontQuery, GenericFamily, ShapeOptions};

/// The runs of `text` in the default sans-serif font: text, family, advance
/// at 16 px.
fn runs(fonts: &mut FontContext, text: &str) -> Vec<(String, String, f32)> {
    let families = [FamilyName::Generic(GenericFamily::SansSerif)];
    let query = FontQuery::new(&families);
    fonts
        .itemize(text, &query)
        .into_iter()
        .map(|run| {
            let part = &text[run.range];
            let family = fonts.font_info(run.font).expect("a font").family.to_owned();
            let shaped = fonts.shape(run.font, 16.0, part, &ShapeOptions::default());
            (part.to_owned(), family, shaped.advance)
        })
        .collect()
}

#[test]
fn emoji_sequences_are_one_picture() {
    let mut fonts = FontContext::system();
    // A face, a skin tone, a flag, a family, a selected heart, a keycap.
    for emoji in ["😀", "👍🏽", "🇭🇷", "👨‍👩‍👧", "❤️", "1️⃣", "✅"]
    {
        let runs = runs(&mut fonts, emoji);
        assert_eq!(runs.len(), 1, "{emoji}");
        assert_eq!(runs[0].1, "Apple Color Emoji", "{emoji}");
        assert_eq!(runs[0].2, 20.0, "{emoji}");
    }
}

#[test]
fn symbols_and_spaces_stay_text() {
    let mut fonts = FontContext::system();
    let families: Vec<String> = runs(&mut fonts, "😀 a").into_iter().map(|r| r.1).collect();
    assert_eq!(families, ["Apple Color Emoji", "Helvetica"]);
    for symbol in ["❤", "✔", "➜", "❤\u{FE0E}"] {
        assert_eq!(runs(&mut fonts, symbol)[0].1, "Zapf Dingbats", "{symbol}");
    }
    for text in ["©", "1", "#"] {
        assert_eq!(runs(&mut fonts, text)[0].1, "Helvetica", "{text}");
    }
}

#[test]
fn the_test_fonts_have_no_rules_of_macos() {
    assert!(FontContext::system().mac_rules());
    assert!(!FontContext::for_tests().mac_rules());
}
