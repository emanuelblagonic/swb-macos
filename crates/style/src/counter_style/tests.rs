//! Tests of the counter styles against the marker texts of Chrome 159, read from its
//! accessibility tree.

use std::sync::Arc;

use super::{CounterStyleRule, CounterStyles, ListStyleType, MAX_TEXT, Symbols};

const ALL: usize = usize::MAX;

/// The rules of the style sheet `css`.
fn rules(css: &str) -> Vec<Arc<CounterStyleRule>> {
    swb_css::parse_stylesheet(css)
        .rules
        .iter()
        .map(|rule| match rule {
            swb_css::CssRule::CounterStyle(rule) => Arc::new(CounterStyleRule::new(rule)),
            other => panic!("not a counter style: {other:?}"),
        })
        .collect()
}

fn styles(css: &str) -> CounterStyles {
    CounterStyles::new(rules(css).iter())
}

/// The texts of the counter values `values`, as `counter(c, name)` writes them.
fn texts(styles: &CounterStyles, name: &str, values: &[i32]) -> Vec<String> {
    let style = ListStyleType::from_name(name);
    let text = |&value: &i32| {
        let mut out = String::new();
        styles.counter_text(&style, value, &mut out);
        out
    };
    values.iter().map(text).collect()
}

#[test]
fn predefined_styles_write_chromes_markers() {
    let data = include_str!("../../tests/data/counter-styles.txt");
    let styles = CounterStyles::default();
    let (mut count, mut bad) = (0, Vec::new());
    for line in data.lines().filter(|line| !line.starts_with('#')) {
        let (name, values) = line.split_once('|').expect("a name");
        let style = ListStyleType::from_name(name);
        for pair in values.split_terminator('|') {
            let (value, expected) = pair.split_once('=').expect("a value");
            let value: i32 = value.parse().expect("an integer");
            let text = styles.marker_text(&style, value, ALL);
            count += 1;
            if text != expected {
                bad.push(format!("{name} {value}: {text:?}, Chrome {expected:?}"));
            }
        }
    }
    assert!(count > 10_000, "{count} texts");
    assert!(
        bad.is_empty(),
        "{} of {count}:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// The styles that the rules of `counter-style-rules.txt` name.
const OTHERS: &str = "@counter-style x-self{system:extends x-self;suffix:'s '}\
    @counter-style x-self2{system:fixed;symbols:Q;fallback:x-self2}\
    @counter-style x-fb{system:fixed 3;symbols:L M;fallback:x-fb2}\
    @counter-style x-fb2{system:fixed 5;symbols:O;fallback:x-fb}";

#[test]
fn rules_write_chromes_texts() {
    let data = include_str!("../../tests/data/counter-style-rules.txt");
    let mut lines = data.lines().skip_while(|line| line.starts_with('#'));
    let values: Vec<i32> = lines
        .next()
        .expect("the values")
        .split(' ')
        .filter_map(|word| word.parse().ok())
        .collect();
    let (mut count, mut bad) = (0, Vec::new());
    while let (Some(descriptors), Some(css), Some(expected)) =
        (lines.next(), lines.next(), lines.next())
    {
        let name = format!("c{count}");
        count += 1;
        let sheet = format!("{OTHERS}@counter-style {name}{{{descriptors}}}");
        let rules = rules(&sheet);
        let text = rules.last().map(|rule| rule.css_text());
        if text.as_deref() != Some(css) {
            bad.push(format!("{descriptors}: {text:?}, Chrome {css:?}"));
        }
        let styles = CounterStyles::new(rules.iter());
        let style = ListStyleType::from_name(&name);
        for (&value, expected) in values.iter().zip(expected.split_terminator('|')) {
            let text = styles.marker_text(&style, value, ALL);
            if text != expected {
                bad.push(format!(
                    "{descriptors} {value}: {text:?}, Chrome {expected:?}"
                ));
            }
        }
    }
    assert_eq!(count, 70);
    assert!(bad.is_empty(), "{}:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn symbols_functions_count_as_their_system_does() {
    let symbols = |system, symbols: &[&str]| {
        Symbols::new(system, symbols).map(|s| ListStyleType::Symbols(Arc::new(s)))
    };
    let styles = CounterStyles::default();
    for (system, list, expected) in [
        (None, &["*", "+"][..], ["-1 ", "0 ", "* ", "+ ", "** "]),
        (Some("cyclic"), &["a", "b"], ["a ", "b ", "a ", "b ", "a "]),
        (
            Some("numeric"),
            &["0", "1"],
            ["-1 ", "0 ", "1 ", "10 ", "11 "],
        ),
        (
            Some("alphabetic"),
            &["a", "b"],
            ["-1 ", "0 ", "a ", "b ", "aa "],
        ),
        (Some("FIXED"), &["a", "b"], ["-1 ", "0 ", "a ", "b ", "3 "]),
    ] {
        let style = symbols(system, list).expect("a valid function");
        let texts = [-1, 0, 1, 2, 3].map(|value| styles.marker_text(&style, value, ALL));
        assert_eq!(texts, expected, "{system:?}");
    }
    for (system, list) in [
        (None, &[][..]),
        (Some("numeric"), &["a"]),
        (Some("alphabetic"), &["a"]),
        (Some("additive"), &["a"]),
        (Some("extends"), &["a"]),
    ] {
        assert_eq!(symbols(system, list), None, "{system:?}");
    }
}

#[test]
fn a_rule_without_symbols_hides_no_style() {
    let styles = styles(
        "@counter-style a { system: cyclic; symbols: one }\
         @counter-style a { system: cyclic }\
         @counter-style lower-greek { }\
         @counter-style LOWER-roman { system: cyclic; symbols: R }\
         @counter-style Foo { system: cyclic; symbols: F }",
    );
    for (name, text) in [
        ("a", "one"),
        ("lower-greek", "\u{3B7}"),
        ("lower-roman", "R"),
        ("Foo", "F"),
        ("foo", "7"),
    ] {
        assert_eq!(texts(&styles, name, &[7]), [text], "{name}");
    }
}

#[test]
fn styles_that_extend_each_other() {
    // The rules of a circle extend `decimal`, and so does one that leads to it.
    let styles = styles(
        "@counter-style a { system: extends b; prefix: 'a' }\
         @counter-style b { system: extends c; suffix: 'b' }\
         @counter-style c { system: extends b; suffix: 'c' }\
         @counter-style d { system: extends lower-roman; suffix: 'd' }\
         @counter-style e { system: extends d; prefix: 'e' }",
    );
    for (name, text) in [
        ("a", "a7b"),
        ("b", "7b"),
        ("c", "7c"),
        ("d", "viid"),
        ("e", "eviid"),
    ] {
        let style = ListStyleType::from_name(name);
        assert_eq!(styles.marker_text(&style, 7, ALL), text, "{name}");
    }
}

#[test]
fn a_text_has_at_most_120_symbols() {
    let styles = styles(
        "@counter-style s { system: symbolic; symbols: '*' }\
         @counter-style a { system: additive; additive-symbols: 1 '+' }\
         @counter-style p { system: extends decimal; pad: 120 'x' }\
         @counter-style q { system: extends decimal; pad: 121 'x' }",
    );
    assert_eq!(
        texts(&styles, "s", &[120, 121]),
        ["*".repeat(120), "121".to_owned()]
    );
    assert_eq!(
        texts(&styles, "a", &[120, 121]),
        ["+".repeat(120), "121".to_owned()]
    );
    assert_eq!(texts(&styles, "p", &[1]), ["x".repeat(119) + "1"]);
    assert_eq!(texts(&styles, "q", &[1]), ["1"]);
}

#[test]
fn long_symbols_and_long_chains_stay_small() {
    let long = "x".repeat(MAX_TEXT + 1);
    let chain: Vec<String> = (0..1000)
        .map(|i| {
            format!(
                "@counter-style f{i} {{ system: fixed 9; symbols: z; fallback: f{} }}",
                i + 1
            )
        })
        .collect();
    let chain = chain.concat();
    let styles = styles(&format!(
        "@counter-style l {{ system: cyclic; symbols: {long} }}\
         @counter-style n {{ system: extends decimal; negative: {long} }}\
         @counter-style s {{ system: extends decimal; suffix: {long} }}\
         {chain}"
    ));
    assert_eq!(texts(&styles, "l", &[5]), ["5"]);
    assert_eq!(texts(&styles, "n", &[-5, 5]), ["-5", "5"]);
    assert_eq!(texts(&styles, "f0", &[5]), ["5"]);
    let style = ListStyleType::from_name("s");
    assert_eq!(styles.marker_text(&style, 5, 10).len(), 10);
    let text = ListStyleType::String(Arc::from("\u{e9}".repeat(10)));
    assert_eq!(styles.marker_text(&text, 5, 5), "\u{e9}\u{e9}");
}
